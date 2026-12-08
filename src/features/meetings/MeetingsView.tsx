/**
 * Page Réunions (recette « Liste et fiche ») : les réunions enregistrées ou importées, et la fiche de la réunion
 * choisie dans le panneau de détail : enregistrement en cours, compte rendu, locuteurs, transcription.
 *
 * Chargement : la dernière liste connue s’affiche tout de suite, puis se relit ; la fiche se lit à la sélection.
 * Les passages transcrits, le niveau sonore et l’avancement arrivent par événements, sans relecture.
 */
import { Mic, Settings2, Square, Upload } from "lucide-react";
import { type ReactNode, useDeferredValue, useEffect, useLayoutEffect, useState } from "react";
import {
  type Action,
  Alert,
  BulletList,
  type DetailSection,
  Drawer,
  List,
  ListPage,
  type ListPageColumn,
  ProgressBar,
  Stack,
  type StatusMap,
  Text,
} from "socle-ui";
import { useStore } from "zustand";
import { pickFiles, pickSaveFile } from "../../lib/native";
import { useRetain } from "../../shell/domainStore";
import { notify } from "../../shell/notifications";
import { api, clock, type Meeting, type MeetingRow, type SearchHit, type Segment, STATUS_LABELS } from "./api";
import { NameDialog, SettingsDialog, SpeakerDialog } from "./dialogs";
import { writeSummary } from "./report";
import { listenLive, meetingStore, meetingsStore, useMeetingsDetail, useMeetingsLive, useMeetingsPage } from "./store";

const icon = { size: 16, "aria-hidden": true } as const;
const message = (error: unknown) => (error instanceof Error ? error.message : String(error));
const failed = (title: string) => (error: unknown) => notify({ title, description: message(error), tone: "error" });

/** Formats d’enregistrement acceptés à l’import. */
const AUDIO = ["wav", "mp3", "m4a", "mp4", "aac", "flac", "ogg", "oga", "mov"];

const STATUSES: StatusMap = {
  recording: { label: STATUS_LABELS.recording, tone: "danger" },
  importing: { label: STATUS_LABELS.importing, tone: "running" },
  transcribing: { label: STATUS_LABELS.transcribing, tone: "running" },
  diarizing: { label: STATUS_LABELS.diarizing, tone: "running" },
  ready: { label: STATUS_LABELS.ready, tone: "success" },
  failed: { label: STATUS_LABELS.failed, tone: "danger" },
};

interface Row {
  id: string;
  title: string;
  createdAt: string;
  durationMs: number;
  speakers: number | null;
  status: string;
  found: string | null;
  [key: string]: unknown;
}

type Opened =
  | { kind: "settings" }
  | { kind: "rename"; meeting: Meeting }
  | { kind: "speaker"; meeting: string; speaker: Meeting["speakers"][number] };

/** Un niveau RMS (0 à 1) en pourcentage lisible : la parole tourne autour de 0,05. */
const loudness = (rms: number | undefined) => Math.min(100, Math.round(Math.sqrt(rms ?? 0) * 140));

/** Passages consécutifs d’un même locuteur, réunis en un paragraphe. */
function paragraphs(meeting: Meeting) {
  const names = new Map(meeting.speakers.map((speaker) => [speaker.speaker, speaker.name]));
  const out: Array<{ key: number; who: string; at: number; text: string }> = [];
  let last: { speaker: number | null; entry: (typeof out)[number] } | null = null;
  for (const segment of meeting.segments as Segment[]) {
    if (last && last.speaker === segment.speaker) {
      last.entry.text = `${last.entry.text} ${segment.text}`;
      continue;
    }
    const who = segment.speaker === null ? "" : (names.get(segment.speaker) ?? `Locuteur ${segment.speaker + 1}`);
    const entry = { key: segment.idx, who, at: segment.startMs, text: segment.text };
    out.push(entry);
    last = { speaker: segment.speaker, entry };
  }
  return out;
}

function Transcript({ meeting }: { meeting: Meeting }) {
  if (meeting.segments.length === 0) return undefined;
  return (
    <Stack gap={12}>
      {paragraphs(meeting).map((paragraph) => (
        <Stack key={paragraph.key} gap={4}>
          <Text size="meta" tone="muted">
            {paragraph.who ? `${paragraph.who} · ${clock(paragraph.at)}` : clock(paragraph.at)}
          </Text>
          <Text>{paragraph.text}</Text>
        </Stack>
      ))}
    </Stack>
  );
}

function Summary({ meeting }: { meeting: Meeting }) {
  const summary = meeting.summary;
  if (!summary) return undefined;
  return (
    <Stack gap={12}>
      <Text>{summary.summary}</Text>
      {summary.decisions.length ? (
        <Stack gap={4}>
          <Text weight="medium">Décisions</Text>
          <BulletList
            label="Décisions"
            items={summary.decisions.map((decision, index) => ({ key: String(index), content: decision }))}
          />
        </Stack>
      ) : null}
      {summary.actions.length ? (
        <Stack gap={4}>
          <Text weight="medium">Actions</Text>
          <BulletList
            label="Actions"
            items={summary.actions.map((action, index) => ({
              key: String(index),
              content: [action.owner, action.task].filter(Boolean).join(" : ") + (action.due ? ` (${action.due})` : ""),
            }))}
          />
        </Stack>
      ) : null}
    </Stack>
  );
}

async function exportMeeting(meeting: Meeting, format: "docx" | "pdf" | "md") {
  const safe = meeting.title.replace(/[\\/:*?"<>|]/g, "-");
  const path = await pickSaveFile("Exporter la réunion", `${safe}.${format}`);
  if (!path) return;
  const result = await api.export(meeting.id, format, path);
  notify({ title: "Réunion exportée", description: result.path, tone: "success" });
}

async function importFiles() {
  const paths = await pickFiles("Importer un enregistrement", { multiple: true, extensions: AUDIO });
  for (const path of paths) {
    const row = await api.import(path);
    useMeetingsPage.setState({ selected: row.id });
  }
}

/** Fiche de la réunion choisie, montée dans le panneau de détail de la coquille. */
function MeetingDetail({ meetingId, onOpen }: { meetingId: string; onOpen: (opened: Opened) => void }) {
  const store = meetingStore(meetingId);
  useRetain(store);
  // Le store est choisi au rendu : il se lit par le hook fixe de zustand (AGENTS.md, React Compiler).
  const meeting = useStore(store.useStore, (state) => state.data);
  const error = useStore(store.useStore, (state) => state.error);
  const level = useMeetingsLive((state) => state.levels[meetingId]);
  const progress = useMeetingsLive((state) => state.progress[meetingId]);
  const [writing, setWriting] = useState<string | null>(null);

  if (!meeting) return <Drawer isLoading={!error} hasError={Boolean(error)} onRetry={() => void store.refresh()} />;

  const busy = meeting.status !== "ready" && meeting.status !== "failed";
  const hasText = meeting.segments.length > 0;
  const summarize = () => {
    setWriting(meeting.id);
    return writeSummary(meeting.id)
      .then((next) => store.set(next))
      .finally(() => setWriting(null));
  };
  const summaryAction: Action = {
    id: "summary",
    label: meeting.summary ? "Rédiger de nouveau" : "Rédiger le compte rendu",
    onPress: summarize,
    ...(hasText ? {} : { disabledReason: "La réunion n’a pas encore de transcription." }),
    ...(writing === meeting.id ? { isDisabled: true } : {}),
  };
  // Tout dans « … » : la ligne de l’en-tête garde sa place pour le titre.
  const actions: Action[] = [
    { id: "rename", label: "Renommer…", onPress: () => onOpen({ kind: "rename", meeting }) },
    {
      id: "docx",
      label: "Exporter en Word…",
      onPress: () => exportMeeting(meeting, "docx"),
      ...(hasText ? {} : { disabledReason: "Rien à exporter pour l’instant." }),
    },
    {
      id: "pdf",
      label: "Exporter en PDF…",
      onPress: () => exportMeeting(meeting, "pdf"),
      ...(hasText ? {} : { disabledReason: "Rien à exporter pour l’instant." }),
    },
    {
      id: "md",
      label: "Exporter en Markdown…",
      onPress: () => exportMeeting(meeting, "md"),
      ...(hasText ? {} : { disabledReason: "Rien à exporter pour l’instant." }),
    },
    {
      id: "diarize",
      label: "Séparer les voix de nouveau",
      onPress: () => api.diarize(meeting.id),
      ...(busy ? { disabledReason: "Un traitement est déjà en cours." } : {}),
    },
    {
      id: "delete",
      label: "Supprimer…",
      danger: true,
      confirm: {
        title: `Supprimer « ${meeting.title} » ?`,
        message: "L’enregistrement et sa transcription partent à la corbeille.",
        confirmLabel: "Supprimer",
      },
      onPress: () => api.remove(meeting.id).then(() => useMeetingsPage.setState({ selected: null })),
      ...(meeting.status === "recording" ? { disabledReason: "Arrêtez d’abord l’enregistrement." } : {}),
    },
  ];

  const live: DetailSection[] =
    meeting.status === "recording" || meeting.status === "importing" || meeting.status === "diarizing"
      ? [
          {
            id: "live",
            title: meeting.status === "recording" ? "Enregistrement" : STATUS_LABELS[meeting.status],
            fields: level ? [{ id: "elapsed", label: "Durée", value: clock(level.elapsedMs) }] : [],
            content:
              meeting.status === "recording" ? (
                <Stack gap={8}>
                  <ProgressBar label="Micro" value={loudness(level?.mic)} showValue={false} tone="running" />
                  {level?.system !== undefined ? (
                    <ProgressBar
                      label="Son de l’ordinateur"
                      value={loudness(level.system)}
                      showValue={false}
                      tone="running"
                    />
                  ) : null}
                </Stack>
              ) : meeting.status === "diarizing" ? (
                <ProgressBar
                  label="Séparation des voix"
                  value={progress === undefined ? undefined : Math.round(progress * 100)}
                  tone="running"
                />
              ) : (
                <ProgressBar label="Lecture du fichier" tone="running" />
              ),
          },
        ]
      : [];

  const notices = [meeting.error, ...(meeting.notice?.split("\n") ?? [])].filter(Boolean) as string[];
  const sections: DetailSection[] = [
    ...live,
    ...(notices.length
      ? [
          {
            id: "notices",
            title: "À savoir",
            summary: { label: String(notices.length), tone: meeting.error ? "danger" : "warning" } as const,
            content: (
              <Stack gap={8}>
                {notices.map((notice) => (
                  <Alert key={notice} tone={notice === meeting.error ? "danger" : "warning"}>
                    {notice}
                  </Alert>
                ))}
              </Stack>
            ),
          },
        ]
      : []),
    {
      id: "summary",
      title: "Compte rendu",
      empty: hasText ? "Pas encore de compte rendu." : "Le compte rendu se rédige à partir de la transcription.",
      actions: [summaryAction],
      content:
        writing === meeting.id ? (
          <ProgressBar label="Rédaction du compte rendu" tone="running" />
        ) : meeting.summary ? (
          <Summary meeting={meeting} />
        ) : undefined,
    },
    {
      id: "speakers",
      title: "Locuteurs",
      summary: meeting.speakers.length ? String(meeting.speakers.length) : undefined,
      empty: busy ? "Les voix se séparent à la fin de l’enregistrement." : "Aucune voix séparée.",
      content: meeting.speakers.length ? (
        <List
          label="Locuteurs"
          dividers={false}
          selectionMode="none"
          items={meeting.speakers.map((speaker) => ({
            id: String(speaker.speaker),
            title: speaker.name,
            subtitle: speaker.voice ? "Voix reconnue" : speaker.named ? "Nommé" : "À nommer",
            meta: clock(speaker.speechMs),
          }))}
          itemActions={(item) => {
            const speaker = meeting.speakers.find((candidate) => String(candidate.speaker) === item.id);
            return speaker
              ? [
                  {
                    icon: <Mic {...icon} />,
                    label: `Nommer ${item.title}`,
                    onPress: () => onOpen({ kind: "speaker", meeting: meeting.id, speaker }),
                  },
                ]
              : [];
          }}
        />
      ) : undefined,
    },
    {
      id: "transcript",
      title: "Transcription",
      summary: hasText ? String(meeting.segments.length) : undefined,
      empty:
        meeting.status === "recording"
          ? "Les premières phrases arrivent dans quelques secondes."
          : "Aucune parole transcrite.",
      content: hasText ? <Transcript meeting={meeting} /> : undefined,
    },
  ];

  return (
    <Drawer
      header={{
        title: meeting.title,
        subtitle: `${new Date(meeting.createdAt).toLocaleString("fr-FR", { dateStyle: "medium", timeStyle: "short" })} · ${clock(meeting.durationMs)}`,
        status: STATUSES[meeting.status],
        actions,
      }}
      sections={sections}
      hasError={Boolean(error)}
      onRetry={() => void store.refresh()}
      onActionError={(_action, failure) => failed("L’action n’a pas abouti")(failure)}
    />
  );
}

/**
 * Recherche dans les transcriptions et les comptes rendus (index plein texte du cœur, local). La saisie passe en
 * valeur différée ; une réponse arrivée après une autre saisie est ignorée.
 */
function useSearch(query: string): Map<string, SearchHit> | undefined {
  const deferred = useDeferredValue(query.trim());
  const [hits, setHits] = useState<{ query: string; byMeeting: Map<string, SearchHit> } | undefined>();
  useEffect(() => {
    if (deferred.length < 2) return;
    let live = true;
    api
      .search(deferred)
      .then((found) => {
        if (!live) return;
        const byMeeting = new Map<string, SearchHit>();
        for (const hit of found) if (!byMeeting.has(hit.meeting)) byMeeting.set(hit.meeting, hit);
        setHits({ query: deferred, byMeeting });
      })
      .catch((error: unknown) => {
        // Les titres restent cherchés dans la liste ; la recherche dans les transcriptions dit son échec.
        if (live)
          notify({
            title: "Recherche dans les transcriptions impossible",
            description: message(error),
            tone: "error",
            dedupeKey: "réunions:recherche",
          });
      });
    return () => {
      live = false;
    };
  }, [deferred]);
  return hits && hits.query === query.trim() ? hits.byMeeting : undefined;
}

function rowsOf(list: MeetingRow[] | undefined, hits: Map<string, SearchHit> | undefined): Row[] | undefined {
  return list?.map((meeting) => {
    const hit = hits?.get(meeting.id);
    return {
      id: meeting.id,
      title: meeting.title,
      createdAt: meeting.createdAt,
      durationMs: meeting.durationMs,
      speakers: meeting.diarized ? meeting.speakers : null,
      status: meeting.status,
      found: hit && hit.kind !== "title" ? hit.snippet.replace(/[[\]]/g, "") : null,
    };
  });
}

/** Contenu de la page Réunions. */
export default function MeetingsView() {
  useRetain(meetingsStore);
  useEffect(() => listenLive(), []);
  const list = meetingsStore.useStore((state) => state.data);
  const error = meetingsStore.useStore((state) => state.error);
  const updatedAt = meetingsStore.useStore((state) => state.updatedAt);
  const refreshing = meetingsStore.useStore((state) => state.refreshing);
  const selected = useMeetingsPage((state) => state.selected);
  const query = useMeetingsPage((state) => state.query);
  const [opened, setOpened] = useState<Opened | null>(null);
  const hits = useSearch(query);

  const detail: ReactNode = selected ? (
    <MeetingDetail key={selected} meetingId={selected} onOpen={setOpened} />
  ) : (
    <Drawer emptyMessage="Choisissez une réunion pour voir sa transcription." />
  );
  useLayoutEffect(() => {
    useMeetingsDetail.setState({ detail });
  }, [detail]);
  useLayoutEffect(() => () => useMeetingsDetail.setState({ detail: null }), []);

  const recording = list?.find((meeting) => meeting.status === "recording");
  const rows = rowsOf(list, hits);
  const columns: ListPageColumn<Row>[] = [
    { id: "title", label: "Titre", required: true },
    { id: "createdAt", label: "Date", type: "datetime" },
    { id: "durationMs", label: "Durée", type: "duration", durationUnit: "ms" },
    { id: "speakers", label: "Locuteurs", type: "number" },
    { id: "status", label: "État", type: "status", statuses: STATUSES },
    ...(hits?.size ? [{ id: "found", label: "Passage trouvé" }] : []),
  ];

  const actions: Action[] = [
    recording
      ? {
          id: "stop",
          label: "Arrêter l’enregistrement",
          icon: <Square {...icon} />,
          primary: true,
          onPress: () => api.stop(),
        }
      : {
          id: "record",
          label: "Enregistrer",
          icon: <Mic {...icon} />,
          primary: true,
          onPress: () => api.start().then((row) => useMeetingsPage.setState({ selected: row.id })),
        },
    { id: "import", label: "Importer un enregistrement…", icon: <Upload {...icon} />, onPress: importFiles },
    {
      id: "settings",
      label: "Réglages des réunions…",
      icon: <Settings2 {...icon} />,
      onPress: () => setOpened({ kind: "settings" }),
    },
  ];

  return (
    <>
      <ListPage<Row>
        title="Réunions"
        description="Enregistrez une réunion ou importez un fichier : Alfred transcrit, sépare les voix et rédige le compte rendu."
        storageId="reunions"
        rows={rows}
        columns={columns}
        itemName={{ one: "réunion", other: "réunions" }}
        search={{
          label: "les réunions et leurs transcriptions",
          // Une réunion trouvée dans sa transcription reste affichée : la recherche du cœur l’a choisie.
          text: (row) => `${row.title} ${hits?.has(row.id) ? query : ""}`,
        }}
        onStateChange={(state) => {
          if (state.query !== useMeetingsPage.getState().query) useMeetingsPage.setState({ query: state.query });
        }}
        selectedId={selected}
        onSelect={(row) => useMeetingsPage.setState({ selected: row?.id ?? null })}
        actions={actions}
        empty={{
          title: "Aucune réunion",
          description: "Lancez un enregistrement, ou importez le fichier audio d’une réunion passée.",
        }}
        isLoading={refreshing && rows !== undefined}
        hasError={error !== undefined}
        onRetry={() => void meetingsStore.refresh()}
        updatedAt={updatedAt}
        onActionError={(_action, failure) => failed("L’action n’a pas abouti")(failure)}
      />
      {opened?.kind === "settings" ? <SettingsDialog onClose={() => setOpened(null)} /> : null}
      {opened?.kind === "rename" ? (
        <NameDialog
          title="Renommer la réunion"
          label="Titre"
          initial={opened.meeting.title}
          onSave={(title) => api.rename(opened.meeting.id, title).then((next) => meetingStore(next.id).set(next))}
          onClose={() => setOpened(null)}
        />
      ) : null}
      {opened?.kind === "speaker" ? (
        <SpeakerDialog meeting={opened.meeting} speaker={opened.speaker} onClose={() => setOpened(null)} />
      ) : null}
    </>
  );
}
