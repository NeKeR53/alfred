/**
 * Page Activité : ce qui tourne seul dans l’espace (docs/refonte-reglages.md, 2.3). Entrée fixe du pied de la barre
 * latérale. Deux onglets fixes dans la barre du haut :
 * - Suivi : recette « Tableau de suivi » de socle-ui. Un bloc par élément (automatisations de l’espace et des
 *   modules, états rafraîchis, tâches de fond, partages en équipe, scripts à valider), filtre d’état, et sous la
 *   grille les dernières exécutions.
 * - Historique : le Journal en `LogViewer`, filtrable par source et par élément.
 * Les données viennent des stores de chaque domaine : la page n’appelle jamais `invoke` pour lire.
 */
import { Plus } from "lucide-react";
import { type ReactNode, useEffect, useMemo, useState } from "react";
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
  SegmentedControl,
  Select,
  Sparkline,
  Table,
  type TableColumn,
  Tag,
  TagGroup,
} from "socle-ui";
import { useStore } from "zustand";
import { Row, Stack, Text } from "../../kit";
import { useRetain } from "../../shell/domainStore";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import { AutomationForm } from "../automations/AutomationForm";
import { automationsStore } from "../automations/store";
import { JOURNAL_KINDS, journalLines } from "../journal/lines";
import { journalStore, runsStore } from "../journal/store";
import { acceptKept, removeKept } from "../scripts/store";
import { ageOptions } from "../states/model";
import { chooseMaxAge, statesStore } from "../states/store";
import { errorMessage } from "../vault/api";
import { trackActions } from "./actions";
import { type ActivityTab, useActivityView } from "./open";
import { counts, filtered, formatMs, relativeTime, STATUS, type Tracked, type TrackFilter, whenLabel } from "./track";
import { refreshAll, useTracked } from "./useTracked";

/** Onglets fixes de la page, dans la barre du haut. */
export const ACTIVITY_VIEWS: Array<{ id: ActivityTab; label: string; closable: false }> = [
  { id: "track", label: "Suivi", closable: false },
  { id: "history", label: "Historique", closable: false },
];

/** L’heure, rafraîchie régulièrement : « il y a 3 min » avance seul. */
function useNow(every = 30_000) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), every);
    return () => clearInterval(timer);
  }, [every]);
  return now;
}

const tracked = (count: number) => (count > 1 ? `${count} éléments suivis` : `${count} élément suivi`);

function BlockFooter({ item, now }: { item: Tracked; now: number }) {
  const status = STATUS[item.status];
  return (
    <Stack gap="sm">
      {item.status === "run" && item.kind !== "automation" && item.kind !== "sync" ? (
        <ProgressBar label="Exécution en cours" value={item.progress ?? undefined} showValue={item.progress != null} />
      ) : null}
      <Row justify="between" gap="sm">
        <Badge tone={status.tone}>{item.statusLabel ?? status.label}</Badge>
        <Text as="span" size="meta" tone="muted">
          {whenLabel(item, now)}
        </Text>
      </Row>
    </Stack>
  );
}

function BlockContent({ item }: { item: Tracked }) {
  if (item.error) return <Text tone="danger">{item.error}</Text>;
  const durations = item.durations ?? [];
  if (durations.length >= 2 && item.status !== "review")
    return (
      <Stack gap="xs">
        <Text size="meta" tone="muted">{`Durée des ${durations.length} dernières exécutions`}</Text>
        <Sparkline
          values={durations}
          formatValue={formatMs}
          fromZero
          label={`Durée des ${durations.length} dernières exécutions, de ${formatMs(durations[0] ?? 0)} à ${formatMs(durations.at(-1) ?? 0)}`}
        />
      </Stack>
    );
  const last = durations.at(-1);
  const lines = [item.note, last !== undefined ? `Dernière durée : ${formatMs(last)}.` : undefined].filter(Boolean);
  return lines.length > 0 ? <Text>{lines.join(" ")}</Text> : null;
}

const RUN_COLUMNS: TableColumn[] = [
  { id: "name", label: "Élément" },
  { id: "status", label: "État", width: 120 },
  { id: "start", label: "Début", width: 170 },
  { id: "duration", label: "Durée", align: "end", width: 90 },
];

interface RunRow {
  id: string;
  name: string;
  ok: boolean;
  start: string;
  duration: string;
}

/** Les dernières exécutions, tous éléments confondus (sous la grille, 8 lignes au plus). */
function LastRuns({ items, onHistory, now }: { items: Tracked[]; onHistory: () => void; now: number }) {
  // Les mêmes exécutions que les courbes, déjà lues : pas une relecture de 500 lignes du journal pour en montrer 8.
  useRetain(runsStore);
  const runs = runsStore.useStore((state) => state.data);
  const error = runsStore.useStore((state) => state.error);
  const names = useMemo(
    () =>
      new Map(
        items.flatMap((item) => (item.journal ? [[`${item.journal.kind}:${item.journal.subject}`, item.title]] : [])),
      ),
    [items],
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
        name: names.get(key) ?? (key.slice(0, at) === "automation" ? `${subject} (supprimée)` : subject),
        ok: run.ok,
        start: relativeTime(new Date(run.at).getTime(), now),
        duration: run.durationMs === null ? "—" : formatMs(run.durationMs),
      };
    });
  return (
    <PageSection
      framed
      title="Dernières exécutions"
      state={runs !== undefined ? "ready" : error ? "error" : "loading"}
      onRetry={() => void runsStore.refresh()}
      actions={[{ id: "history", label: "Voir l’historique", primary: true, onPress: onHistory }]}
      empty={runs && rows.length === 0 ? { title: "Aucune exécution pour l’instant" } : undefined}
    >
      <Table<RunRow>
        label="Dernières exécutions"
        density="compact"
        selectionMode="none"
        columns={RUN_COLUMNS}
        rows={rows}
        renderCell={(row, column) =>
          column === "status" ? (
            <Badge tone={row.ok ? "success" : "danger"}>{row.ok ? "Réussie" : "En échec"}</Badge>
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
  const script = item.script;
  const [busy, setBusy] = useState<"accept" | "remove">();
  if (!script) return null;
  const act = async (kind: "accept" | "remove") => {
    setBusy(kind);
    try {
      await (kind === "accept" ? acceptKept(script) : removeKept(script));
      notify({ title: kind === "accept" ? "Script accepté" : "Script retiré", tone: "success" });
      onClose();
    } catch (failure) {
      notify({
        title: kind === "accept" ? "Le script n’a pas été accepté" : "Le script n’a pas été retiré",
        description: errorMessage(failure),
        tone: "error",
      });
    } finally {
      setBusy(undefined);
    }
  };
  return (
    <Modal
      isOpen
      title={`Relire « ${script.reference} »`}
      description={`Gardé par l’agent dans ${script.moduleName}.`}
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
            Retirer
          </Button>
          <Button
            variant="primary"
            isPending={busy === "accept"}
            isDisabled={busy === "remove"}
            onPress={() => void act("accept")}
          >
            Accepter
          </Button>
        </>
      }
    >
      <Stack gap="sm">
        <Text>{script.description || "Sans description."}</Text>
        <Text size="meta" tone="muted">
          {script.effect === "write"
            ? "Il écrit chez un service. Accepté, une page ou une automatisation pourra le lancer sans vous demander, dans son état actuel."
            : "Il lit seulement. Accepté, une page ou une automatisation pourra le lancer sans vous demander, dans son état actuel."}
        </Text>
        <Text size="meta" tone="muted">
          Une modification le remet à valider. Retiré, la fonction et son fichier sont supprimés du module.
        </Text>
      </Stack>
    </Modal>
  );
}

/** Âge maximal d’un état rafraîchi : s’applique tout de suite. */
function FreshnessChoice({ item, onClose }: { item: Tracked; onClose: () => void }) {
  const freshness = statesStore.useStore((state) => state.data?.freshness);
  const declared = freshness?.find((row) => row.state === item.refresher?.state);
  return (
    <Modal
      isOpen
      title={`Fraîcheur de « ${item.title} »`}
      description="Une valeur plus jeune s’affiche sans être relue. Plus vieille, elle s’affiche aussi tout de suite, puis se relit en arrière-plan."
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      footer={<Button onPress={onClose}>Fermer</Button>}
    >
      {declared ? (
        <Select
          label="Âge maximal"
          options={ageOptions(declared)}
          value={declared.maxAge ? String(declared.maxAge) : "default"}
          onChange={(id) =>
            void chooseMaxAge(declared.state, !id || id === "default" ? null : Number(id)).catch((failure) =>
              notify({ title: "La fraîcheur n’a pas changé", description: errorMessage(failure), tone: "error" }),
            )
          }
        />
      ) : (
        <Text tone="muted">Cet état n’est plus déclaré par son module.</Text>
      )}
    </Modal>
  );
}

function Track() {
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
  const n = scoped ? counts(scoped) : { fail: 0, run: 0, review: 0 };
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

  const filters: Array<{ value: TrackFilter; label: string }> = [
    { value: "all", label: "Tout" },
    { value: "fail", label: `En échec (${n.fail})` },
    { value: "run", label: `En cours (${n.run})` },
    { value: "review", label: `À valider (${n.review})` },
  ];

  let grid: ReactNode;
  if (!visible || !scoped || (scoped.length === 0 && !complete)) {
    grid =
      errors.length > 0 && complete ? (
        <PageSection framed title="Activité" state="error" onRetry={() => void refreshAll()} />
      ) : (
        <PageSection framed title="Activité" state="loading" />
      );
  } else if (scoped.length === 0) {
    grid = (
      <PageSection
        framed
        title="Activité"
        empty={{
          title: view.module ? `Rien ne tourne seul dans ${moduleName}` : "Rien ne tourne seul",
          description:
            "Les automatisations, états rafraîchis, tâches de fond et partages apparaîtront ici. Vous pouvez aussi demander une automatisation à l’agent.",
          action: {
            id: "new",
            label: "Créer une automatisation",
            onPress: () => useActivityView.getState().set({ editing: "new" }),
          },
        }}
      />
    );
  } else if (visible.length === 0) {
    grid = (
      <PageSection
        framed
        title="Activité"
        empty={{
          title: "Aucun élément dans cet état",
          action: { id: "all", label: "Voir tout", onPress: () => useActivityView.getState().set({ filter: "all" }) },
        }}
      />
    );
  } else {
    grid = (
      <>
        <PageGrid columns={3}>
          {visible.map((item) => (
            <PageSection
              key={item.key}
              framed
              title={item.title}
              description={item.description}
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

  const footer =
    scoped && (complete || scoped.length > 0)
      ? [
          tracked(scoped.length),
          `${n.fail} en échec`,
          `${n.review} à valider`,
          updatedAt ? `mis à jour ${relativeTime(updatedAt, now)}` : undefined,
        ]
          .filter(Boolean)
          .join(" · ")
      : undefined;

  return (
    <Page
      // Filtres de la vue dans le bandeau de la page (D-532, même aspect que le bandeau d’AppShell, D-533).
      toolbarAppearance="band"
      toolbar={
        <Row gap="md">
          <SegmentedControl
            label="État"
            options={filters}
            value={view.filter}
            onChange={(value) => useActivityView.getState().set({ filter: value as TrackFilter })}
          />
          {view.module ? (
            <TagGroup label="Filtre" hideLabel onRemove={() => useActivityView.getState().set({ module: undefined })}>
              <Tag id="module">{`Module : ${moduleName}`}</Tag>
            </TagGroup>
          ) : null}
        </Row>
      }
      actions={[
        {
          id: "new",
          label: "Nouvelle automatisation",
          icon: <Plus size={16} aria-hidden="true" />,
          onPress: () => useActivityView.getState().set({ editing: "new" }),
        },
        {
          id: "refresh",
          label: "Actualiser",
          kind: "refresh",
          onPress: () => refreshAll(),
        },
      ]}
      actionsLabel="Activité"
      isRefreshing={refreshing}
      footer={footer}
    >
      {errors.length > 0 && visible ? (
        <Alert tone="danger" action={{ label: "Réessayer", onPress: () => void refreshAll() }}>
          {`Lecture impossible pour ${errors.join(", ")}. Les autres éléments restent à jour.`}
        </Alert>
      ) : null}
      {grid}
      {editing && automations ? (
        <AutomationForm
          initial={editing === "new" ? undefined : editing}
          functions={automations.functions}
          maxMinutes={automations.maxAgentMinutes ?? 120}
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
    { id: ALL, label: "Tous les éléments" },
    ...(modules ?? []).map((module) => ({ id: `module\u0000${module.id}`, label: `Module ${module.name}` })),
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
        <Alert tone="danger" action={{ label: "Réessayer", onPress: () => void store.refresh() }}>
          {entries ? `Le journal n’a pas pu être relu : ${error}` : `Le journal n’a pas pu être lu : ${error}`}
        </Alert>
      ) : null}
      <LogViewer
        label="Journal d’exécution"
        levels
        wrap
        live
        fill
        loading={entries === undefined && !error}
        lines={entries ? journalLines(entries) : []}
        empty={
          <EmptyState
            size="compact"
            title="Aucune exécution"
            description="Chaque appel de fonction, webhook, client, planification, automatisation, tâche de fond, partage ou agent fait par l’espace s’inscrit ici, avec sa durée et son résultat."
          />
        }
        tools={
          <Row gap="sm">
            <Select
              label="Source"
              hideLabel
              width="sm"
              value={filter.kind ?? "all"}
              options={JOURNAL_KINDS.map((kind) => ({ id: kind.value, label: kind.label }))}
              onChange={(id) =>
                setHistory({
                  ...(id && id !== "all" ? { kind: id } : {}),
                  ...(filter.module ? { module: filter.module } : {}),
                })
              }
            />
            <Select
              label="Élément"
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
            label: "Actualiser",
            kind: "refresh",
            isRefreshing: refreshing,
            onPress: () => store.refresh(),
          },
        ]}
      />
    </Page>
  );
}

/** Contenu de la page Activité, selon l’onglet choisi dans la barre du haut. */
export function ActivityPage() {
  const tab = useActivityView((state) => state.tab);
  return tab === "history" ? <History /> : <Track />;
}
