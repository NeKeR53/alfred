/**
 * Réglages › Mémoire : l’année en barres et jusqu’où l’on garde les textes complets, d’où viennent les souvenirs, puis
 * ranger, ouvrir le dossier, choisir le modèle qui range et oublier un module. L’interrupteur et la pause sont dans la
 * barre du haut. Chemin de chargement : le dernier état connu s’affiche, sa relecture le remplace ; les barres viennent
 * après, et un dossier injoignable se dit à leur place, sans retenir le reste.
 */
import { Bot, Cpu, Eraser, FolderOpen, Pause, Play, Sparkles } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { Alert, type CheckTile, RetentionBars, type Setting, useConfirm, useOpenForm } from "socle-ui";
import { messages, useT } from "../../i18n";
import { intlLocale } from "../../i18n/format";
import { errorMessage } from "../../lib/errors";
import { invoke, onNativeEvent, pickFolder } from "../../lib/native";
import { onCoreCatchUp } from "../../shell/coreLag";
import { listIcon } from "../../shell/icons";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import type { RubricView } from "../../shell/types";
import { readModuleProviders } from "../aiModels/api";
import { configureModule } from "../aiModels/configure";
import { moduleTile } from "../modules/moduleTile";
import { AgentLogoIcon } from "../roster/agentLogo";
import { ALFRED_AGENT, knownAgents, rosterStore } from "../roster/store";
import {
  consolidateMemory,
  describeMemoryModel,
  forgetMemory,
  MEMORY_CHANGED,
  MEMORY_SCOPE,
  type MemoryModel,
  type MemoryOverview,
  type MemoryPatch,
  type MemoryWeeks,
  readMemory,
  readMemoryModel,
  readMemoryWeeks,
  updateMemory,
} from "./api";
import { useRememberedFacts } from "./RememberedFacts";

/** Un an de barres, en jours, et les durées permises des textes complets. */
const YEAR = 365;
const RAW_DAYS = [30, 90, 180, YEAR];

/** Date et heure courtes d’un horodatage ISO, ou rien. */
function when(value: string | null): string | null {
  if (!value) return null;
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return null;
  return date.toLocaleString(intlLocale(), { day: "numeric", month: "long", hour: "2-digit", minute: "2-digit" });
}

function statusLine({ status }: MemoryOverview): string {
  const t = messages().memory.status;
  const consolidated = when(status.consolidatedAt);
  return `${[t.files(status.files), ...(consolidated ? [t.consolidatedAt(consolidated)] : [])].join(", ")}.`;
}

/** Des textes complets plus vieux que `days` sont-ils encore là ? Sans compte lu, on le suppose. */
function wouldErase(weeks: MemoryWeeks | undefined, days: number): boolean {
  if (!weeks) return true;
  const kept = Math.floor(days / 7);
  return weeks.raw.slice(0, Math.max(0, weeks.raw.length - kept)).some((count) => count > 0);
}

/** L’état de la mémoire, relu à chaque changement annoncé par le cœur. */
export function useMemory() {
  const [overview, setOverview] = useLastKnown<MemoryOverview | undefined>("memoire/etat", undefined);
  const [model, setModel] = useLastKnown<MemoryModel | undefined>("memoire/modele", undefined);
  const [error, setError] = useState<string>();
  const [modelError, setModelError] = useState<string>();

  const load = useCallback(async () => {
    try {
      setOverview(await readMemory());
      setError(undefined);
    } catch (failure) {
      setError(errorMessage(failure));
    }
  }, [setOverview]);

  const loadModel = useCallback(async () => {
    try {
      setModel(await readMemoryModel());
      setModelError(undefined);
    } catch (failure) {
      // Le dernier modèle connu reste affiché ; la ligne dit que la lecture a échoué.
      setModelError(errorMessage(failure));
    }
  }, [setModel]);

  useEffect(() => {
    void load();
    void loadModel();
    const stops = [
      onNativeEvent(MEMORY_CHANGED, () => void load()),
      onNativeEvent("ai:providers", () => void loadModel()),
      onCoreCatchUp(load),
    ];
    return () => {
      for (const stop of stops) stop?.();
    };
  }, [load, loadModel]);

  /** Applique un réglage ; l’écran suit la réponse du cœur. Rejette si le cœur refuse (la valeur revient). */
  const update = async (patch: MemoryPatch) => {
    setOverview(await updateMemory(patch));
  };

  return { overview, model, modelError, setModel, error, update, reload: load };
}

/**
 * Choisir le modèle de la consolidation, dans la modale commune des modèles d’IA (comme un module : la mémoire suit
 * le modèle de langage, ou garde le sien). Sert à l’accueil et aux Réglages.
 */
export function useEditMemoryModel(_model: MemoryModel | undefined, onSaved: (model: MemoryModel) => void) {
  const openForm = useOpenForm();
  return async () => {
    const attempt = async () => {
      const modules = await readModuleProviders();
      const memory = modules.find((module) => module.module === MEMORY_SCOPE);
      const step = memory?.steps[0];
      if (!memory || !step) throw new Error(messages().memory.modelSettingUnreadable);
      await configureModule(openForm, step, memory.name, undefined);
      onSaved(await readMemoryModel());
    };
    await attempt().catch((failure) => {
      notify({
        title: messages().memory.modelNotChanged,
        description: errorMessage(failure),
        tone: "error",
      });
    });
  };
}

/** Les barres de l’année, relues quand la mémoire a changé. Leur échec ne touche pas le reste de la rubrique. */
function useMemoryWeeks(overview: MemoryOverview | undefined) {
  const [weeks, setWeeks] = useLastKnown<MemoryWeeks | undefined>("memoire/semaines", undefined);
  const [error, setError] = useState<string>();
  const [attempt, setAttempt] = useState(0);
  const isReadable = overview?.folderExists ?? false;
  const version =
    overview && `${overview.folder} ${overview.status.indexedAt} ${overview.status.consolidatedAt} ${attempt}`;

  // biome-ignore lint/correctness/useExhaustiveDependencies: relu à chaque état nouveau de la mémoire.
  useEffect(() => {
    if (!isReadable) return;
    let isCurrent = true;
    readMemoryWeeks().then(
      (read) => {
        if (!isCurrent) return;
        setWeeks(read);
        setError(undefined);
      },
      (failure) => {
        if (isCurrent) setError(errorMessage(failure));
      },
    );
    return () => {
      isCurrent = false;
    };
  }, [isReadable, version]);

  return { weeks: isReadable ? weeks : undefined, error, retry: () => setAttempt((count) => count + 1) };
}

export function useMemoryRubric(): RubricView {
  const { overview, model, modelError, setModel, error, update, reload } = useMemory();
  const { weeks, error: weeksError, retry } = useMemoryWeeks(overview);
  const editModel = useEditMemoryModel(model, setModel);
  /** L’état au moment du clic sur « Ranger maintenant » : le cœur en envoie un autre dès qu’il commence. */
  const [asked, setAsked] = useState<MemoryOverview>();
  const facts = useRememberedFacts();
  const roster = rosterStore.useStore((state) => state.data);
  const shellSections = useShell((state) => state.snapshot?.sections);
  const openForm = useOpenForm();
  const confirm = useConfirm();
  const t = useT();
  const m = t.memory;

  if (!overview) {
    return {
      sections: [
        error
          ? {
              id: "memory",
              content: (
                <Alert
                  announce
                  tone="danger"
                  title={m.readFailed}
                  action={{ label: t.common.retry, onPress: () => void reload() }}
                >
                  {error}
                </Alert>
              ),
            }
          : { id: "memory", isLoading: true },
      ],
    };
  }

  const { settings, status, general, folder, folderExists } = overview;
  /** Une action hors d’une valeur affichée : son échec se dit ici. */
  const run = (work: () => Promise<unknown>, title: string) =>
    void work().catch((failure) => notify({ title, description: errorMessage(failure), tone: "error" }));

  const agents = knownAgents(roster);
  const tiles: CheckTile[] = overview.sources.map((source) => {
    const isAlfred = source.id === "agent";
    if (!isAlfred && !source.agent)
      // Un module secret n’est jamais noté.
      return {
        id: source.id,
        label: source.name,
        ...moduleTile(source.id, shellSections),
        ...(source.secret ? { isDisabled: true } : {}),
      };
    const id = isAlfred ? ALFRED_AGENT : source.id.replace(/^agent:/, "");
    const agent = agents.find((known) => known.id === id);
    return {
      id: source.id,
      label: agent?.name ?? source.name,
      icon: agent ? (
        <AgentLogoIcon id={id} icon={agent.icon} iconUrl={agent.iconUrl} glyph={agent.glyph} size={16} />
      ) : (
        listIcon(Bot)
      ),
      ...(agent?.hue ? { hue: agent.hue } : {}),
      isAgent: true,
    };
  });
  const nameOf = (id: string) => tiles.find((tile) => tile.id === id)?.label ?? id;
  const noted = overview.sources.filter((source) => source.noted).map((source) => source.id);

  const note = async (next: string[]) => {
    const added = next.filter((id) => !noted.includes(id));
    const removed = noted.filter((id) => !next.includes(id));
    for (const module of added) await update({ module, noted: true });
    for (const module of removed) {
      await update({ module, noted: false });
      notify({
        title: m.noLongerNoted(nameOf(module)),
        action: { label: t.common.undo, run: () => run(() => update({ module, noted: true }), t.aiModels.notSaved) },
      });
    }
  };

  const labelOf = (days: number) => m.months[days as keyof typeof m.months] ?? m.days(days);
  const keepRaw = async (rawDays: number) => {
    if (rawDays < settings.rawDays && wouldErase(weeks, rawDays)) {
      const accepted = await confirm({
        title: m.shortenTitle(labelOf(rawDays)),
        message: m.shortenMessage,
        confirmLabel: m.shortenConfirm,
        tone: "danger",
      });
      if (!accepted) return;
    }
    await update({ rawDays });
  };

  const chooseFolder = async () => {
    const path = await pickFolder(m.folderPick);
    if (path) await update({ folder: path });
  };

  const consolidate = async () => {
    setAsked(overview);
    try {
      await consolidateMemory();
    } catch (failure) {
      setAsked(undefined);
      throw failure;
    }
  };

  const forgetModule = () =>
    openForm({
      title: m.forgetTitle,
      description: m.forgetDescription,
      submitLabel: m.forgetSubmit,
      initialValues: { module: null },
      fields: [
        {
          name: "module",
          type: "select",
          label: m.forgetModule,
          isRequired: true,
          options: tiles.map(({ id, label }) => ({ id, label })),
        },
      ],
      onSubmit: async (values) => {
        const module = String(values.module ?? "");
        const result = await forgetMemory({ module });
        notify({ title: m.forgotten(nameOf(module)), description: m.removed(result.removed), tone: "success" });
      },
    });

  const action = (
    id: string,
    label: string,
    icon: typeof Bot,
    onPress: () => unknown,
    isDisabled = false,
  ): Setting => ({
    type: "action",
    id,
    label,
    action: { id, label, icon: listIcon(icon), onPress, isDisabled },
  });

  const isWorking = status.consolidating || asked === overview;
  // La mémoire note, mais le dossier choisi n’est plus là : un disque débranché, un partage muet. Celui d’office se crée à
  // la première note.
  const isLost = general && !settings.paused && !folderExists && settings.folder !== null;
  const problem = isLost
    ? { title: m.folderLost, text: folder, retry: () => void reload() }
    : error
      ? // La dernière valeur connue reste affichée ; l’échec de sa relecture se dit.
        { title: m.readFailed, text: error, retry: () => void reload() }
      : weeksError
        ? { title: m.weeksFailed, text: weeksError, retry }
        : undefined;
  const alerts = [
    ...(status.error ? [{ id: "error", tone: "danger" as const, title: m.stateFailed, text: status.error }] : []),
    ...(status.writerError
      ? [{ id: "writer", tone: "warning" as const, title: m.limitTitle, text: m.writerFailed(status.writerError) }]
      : []),
    ...(status.semanticError
      ? [
          {
            id: "semantic",
            tone: "warning" as const,
            title: m.limitTitle,
            text: m.semanticUnavailable(status.semanticError),
          },
        ]
      : []),
    ...(modelError ? [{ id: "model", tone: "warning" as const, title: m.modelUnreadable, text: modelError }] : []),
  ];

  return {
    mainSwitch: {
      label: m.title,
      value: general,
      onText: m.on,
      offText: m.off,
      onChange: (value) => update({ general: value }),
    },
    actions: general
      ? [
          {
            id: "paused",
            label: settings.paused ? m.resume : m.pause,
            icon: listIcon(settings.paused ? Play : Pause),
            onPress: () => run(() => update({ paused: !settings.paused }), t.aiModels.notSaved),
          },
        ]
      : [],
    sections: [
      ...alerts.map(({ id, tone, title, text }) => ({
        id: `memory-${id}`,
        content: (
          <Alert tone={tone} title={title}>
            {text}
          </Alert>
        ),
      })),
      {
        id: "keep",
        description: settings.paused && general ? m.describe.paused : undefined,
        content: problem ? (
          <Alert tone="warning" title={problem.title} action={{ label: t.common.retry, onPress: problem.retry }}>
            {problem.text}
          </Alert>
        ) : (
          <RetentionBars
            label={m.rawKept}
            values={weeks?.notes ?? Array<number>(52).fill(0)}
            span={YEAR}
            stops={[...new Set([...RAW_DAYS, Math.min(settings.rawDays, YEAR)])]
              .sort((a, b) => a - b)
              .map((value) => ({ value, label: labelOf(value) }))}
            value={Math.min(settings.rawDays, YEAR)}
            onChange={(days) => run(() => keepRaw(days), t.aiModels.notSaved)}
            oldLabel={m.oldKept}
            recentLabel={m.recentKept}
            isWorking={isWorking}
          />
        ),
      },
      ...(tiles.length
        ? [
            {
              id: "noted",
              settings: [
                {
                  type: "checks" as const,
                  id: "noted",
                  label: m.notedFrom,
                  options: tiles,
                  value: noted,
                  onChange: (ids: string[]) => note(ids),
                },
              ],
            },
          ]
        : []),
      ...(facts ? [facts] : []),
      {
        id: "do",
        description: folderExists ? statusLine(overview) : undefined,
        settings: [
          action(
            "tidy",
            isWorking ? m.tidying : m.consolidateNow,
            Sparkles,
            () => run(consolidate, m.consolidateFailed),
            isWorking || !folderExists,
          ),
          action(
            "folder",
            m.showFolder,
            FolderOpen,
            () => run(() => invoke("files.reveal", { path: folder }), m.folderNotShown),
            !folderExists,
          ),
          action("model", model?.effectiveModel ?? m.chooseModel, Cpu, () => void editModel()),
          ...(tiles.length ? [action("forget", m.forgetTitle, Eraser, () => void forgetModule(), !folderExists)] : []),
        ],
      },
      {
        id: "memory-more",
        advanced: true,
        settings: [
          {
            id: "place",
            type: "item",
            label: m.folder,
            description: folder,
            actions: [
              { id: "change", label: m.changeFolder, onPress: () => run(chooseFolder, m.folderNotChanged) },
              ...(settings.folder
                ? [
                    {
                      id: "default",
                      label: m.defaultFolder,
                      onPress: () => run(() => update({ folder: null }), m.folderNotChanged),
                    },
                  ]
                : []),
            ],
          },
          { id: "tidying", type: "item", label: m.model, description: describeMemoryModel(model) },
        ],
      },
    ],
  };
}
