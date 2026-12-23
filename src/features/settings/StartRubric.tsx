/**
 * Rubrique « Premiers pas », en tête des Réglages : une question à la fois, qui se règle sur place. L’avancée se lit
 * dans le menu (`startProgress.ts`) ; tout fait, l’entrée disparaît à l’ouverture suivante.
 *
 * Chaque étape se calcule depuis l’état d’Alfred ; aucune n’est supposée. Rien ne passe en ligne sans que l’utilisateur
 * le choisisse, modèle par modèle, dans Réglages › Modèles.
 *
 * Chemin de chargement :
 * - premier affichage : les étapes, l’espace ouvert, la dernière vérification des agents et les dernières valeurs
 *   connues de l’IA et des sauvegardes (`useLastKnown`, mêmes clés que leurs rubriques) ;
 * - arrière-plan : `ai.providers` et `backups.settings` en parallèle, une fois ; le catalogue des modules seulement
 *   quand sa question s’affiche ;
 * - panne : la question le dit, avec « Réessayer » ; les autres restent accessibles.
 */
import {
  ArrowRight,
  Clock,
  Cloud,
  Folder,
  FolderPlus,
  HardDrive,
  Laptop,
  MessageCircle,
  Package,
  RefreshCw,
} from "lucide-react";
import { useEffect, useState } from "react";
import {
  Alert,
  Button,
  EmptyState,
  type GridTile,
  ProgramCards,
  ProgressIndicator,
  type SettingsSection,
  Stack,
  TileGrid,
} from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { inTauri, invoke, pickFolder } from "../../lib/native";
import { AlfredIcon } from "../../shell/AlfredIcon";
import { listIcon } from "../../shell/icons";
import { useLastKnown } from "../../shell/lastKnown";
import { notify } from "../../shell/notifications";
import { useShell } from "../../shell/store";
import type { RubricView } from "../../shell/types";
import { ALL_PROVIDERS, checkHarnesses, useHarnesses } from "../agent/harness/installed";
import { programCard } from "../agentSettings/programs";
import { type AiProviders, readProviders, setProvider } from "../aiModels/api";
import { moduleHue } from "../modules/moduleTile";
import { cannotInstall } from "../modules/page/ModuleWindow";
import { useModules } from "../modules/store";
import { installModule } from "../setup/install";
import { useSpaceActions } from "../space/spaceActions";
import { openSettings } from "./open";
import { rememberAnswer, rememberStart, useStartProgress } from "./startProgress";

interface BackupSettings {
  keep: number;
  copyDir?: string;
}

const STEPS = ["space", "agent", "ai", "module", "copy"] as const;
type StepId = (typeof STEPS)[number];

/** Modules proposés d’abord : une rangée ou deux, le reste est dans Découvrir. */
const PROPOSED = 6;

/** L’utilisateur a déjà dit où travaille l’IA : un service par défaut, ou une place choisie pour un travail. */
export function aiChosen(providers: AiProviders): boolean {
  const { mode } = providers.default;
  return mode === "remote" || mode === "managed" || providers.providers.some((one) => one.mode !== "default");
}

export function useStartRubric(): RubricView {
  const t = useT();
  const s = t.rubrics.start;
  const snapshot = useShell((state) => state.snapshot);
  const probes = useHarnesses((state) => state.probes);
  const answered = useStartProgress((state) => state.answered);
  const catalog = useModules((state) => state.catalog);
  const overview = useModules((state) => state.overview);
  const catalogFailure = useModules((state) => state.failures.catalog ?? state.failures.marketplaces);
  const [providers, setProviders] = useLastKnown<AiProviders | undefined>("ia/fournisseurs", undefined);
  const [backups, setBackups] = useLastKnown<BackupSettings | undefined>("sauvegardes/reglages", undefined);
  const [errors, setErrors] = useState<{ ai?: string; copy?: string }>({});
  // Une étape faite qu’on revoit ; sinon, la première qui reste.
  const [revisited, setRevisited] = useState<StepId>();
  const actions = useSpaceActions();
  const space = snapshot?.path;

  // Les lectures partent ensemble ; chacune remplit son étape dès qu’elle répond.
  const read = () => {
    readProviders().then(
      (next) => {
        setProviders(next);
        setErrors((current) => ({ ...current, ai: undefined }));
      },
      (failure) => setErrors((current) => ({ ...current, ai: errorMessage(failure) })),
    );
    invoke<BackupSettings>("backups.settings").then(
      (next) => {
        setBackups(next);
        setErrors((current) => ({ ...current, copy: undefined }));
      },
      (failure) => setErrors((current) => ({ ...current, copy: errorMessage(failure) })),
    );
  };
  // biome-ignore lint/correctness/useExhaustiveDependencies: `space` relit l’état quand l’espace change.
  useEffect(() => {
    if (space) read();
  }, [space]);

  const programs = ALL_PROVIDERS.map((provider) => programCard(provider, probes[provider], checkHarnesses));

  /** Fait, à faire, ou `undefined` : pas encore su. */
  const done: Record<StepId, boolean | undefined> = {
    space: Boolean(snapshot),
    agent: programs.some((program) => program.state === "ready")
      ? true
      : programs.some((program) => program.state === "checking")
        ? undefined
        : false,
    ai: answered.includes("ai") || (providers ? aiChosen(providers) : errors.ai ? false : undefined),
    module: snapshot ? snapshot.modules.length > 0 : undefined,
    copy: answered.includes("copy") || (backups ? Boolean(backups.copyDir) : errors.copy ? false : undefined),
  };
  const count = STEPS.filter((id) => done[id]).length;
  // L’avancée attend toutes les réponses : comptée trop tôt, elle reculerait ou se lirait comme finie.
  const settled = STEPS.every((id) => done[id] !== undefined);
  useEffect(() => {
    if (settled && space) rememberStart({ space, done: count, total: STEPS.length });
  }, [settled, space, count]);

  const next = STEPS.find((id) => !done[id]);
  const current = revisited ?? next;

  // Le catalogue se lit seulement quand on demande un module.
  useEffect(() => {
    if (current === "module" && useModules.getState().catalog === undefined) void useModules.getState().loadCatalog();
  }, [current]);

  if (!current)
    return {
      sections: [
        {
          id: "finished",
          content: (
            <EmptyState
              icon={<AlfredIcon />}
              title={s.finished}
              action={
                <Button
                  variant="primary"
                  icon={listIcon(MessageCircle)}
                  onPress={() => useShell.getState().setView({ kind: "agent" })}
                >
                  {s.talk}
                </Button>
              }
            />
          ),
        },
      ],
    };

  const keepLocal = async () => {
    // Déjà ici : rien à écrire, la réponse suffit.
    if (providers?.default.mode !== "local") {
      try {
        await setProvider({ capability: "default", mode: "local" });
      } catch (failure) {
        notify({ title: t.aiModels.notSaved, description: errorMessage(failure), tone: "error" });
        return;
      }
    }
    rememberAnswer("ai");
    setRevisited(undefined);
    read();
  };

  const chooseDisk = async () => {
    if (!inTauri) return openSettings("sauvegardes");
    const dir = await pickFolder(t.backups.copyDirPick);
    if (!dir) return;
    try {
      setBackups(await invoke<BackupSettings>("backups.setSettings", { copyDir: dir }));
      setRevisited(undefined);
    } catch (failure) {
      notify({ title: t.backups.notChanged, description: errorMessage(failure), tone: "error" });
    }
  };

  const unread = (detail: string) => (
    <Alert tone="danger" title={s.unread} action={{ label: t.common.retry, onPress: read }}>
      {detail}
    </Alert>
  );
  const cards = (tiles: GridTile[]) => <TileGrid look="cards" label={s.ask[current]} tiles={tiles} />;

  const installed = new Set((overview ?? []).map((module) => module.module));
  const proposed = catalog
    ?.filter(
      (entry) =>
        !entry.module.own &&
        entry.module.installed == null &&
        !installed.has(entry.module.id) &&
        !cannotInstall(entry, t.modules.installed.cannotInstall),
    )
    .slice(0, PROPOSED);
  const discover = () => openSettings("modules:decouvrir");

  const answers: Record<StepId, () => SettingsSection["content"]> = {
    space: () =>
      cards([
        {
          id: "create",
          label: t.rubrics.spaces.create,
          icon: listIcon(FolderPlus),
          hue: "blue",
          onPress: actions.create,
        },
        {
          id: "open",
          label: t.rubrics.spaces.openFolder,
          icon: listIcon(Folder),
          hue: "steel",
          onPress: actions.openOther,
        },
      ]),
    agent: () => <ProgramCards label={s.ask.agent} programs={programs} />,
    ai: () =>
      errors.ai && !providers
        ? unread(errors.ai)
        : cards([
            { id: "here", label: s.here, icon: listIcon(Laptop), hue: "blue", onPress: () => void keepLocal() },
            // Rien ne part en ligne d’ici : le service et sa clé se choisissent travail par travail.
            {
              id: "online",
              label: s.online,
              icon: listIcon(Cloud),
              hue: "steel",
              onPress: () => openSettings("modeles:autres"),
            },
          ]),
    module: () =>
      proposed?.length || (!catalog && !catalogFailure) ? (
        <TileGrid
          label={s.ask.module}
          tiles={(proposed ?? []).map((entry) => ({
            id: entry.key,
            label: entry.module.name || entry.module.id,
            icon: listIcon(Package),
            hue: moduleHue(entry.module.id),
            onPress: () => void installModule(entry),
          }))}
          {...(catalog ? {} : { loading: PROPOSED })}
        />
      ) : !catalog && catalogFailure ? (
        <Alert
          tone="danger"
          title={t.rubrics.sources.unread}
          action={{ label: t.common.retry, onPress: () => void useModules.getState().loadCatalog() }}
        >
          {catalogFailure}
        </Alert>
      ) : (
        <EmptyState icon={<Package aria-hidden="true" />} title={t.rubrics.sources.none} />
      ),
    copy: () =>
      errors.copy && !backups
        ? unread(errors.copy)
        : cards([
            { id: "disk", label: s.disk, icon: listIcon(HardDrive), hue: "blue", onPress: () => void chooseDisk() },
            {
              id: "later",
              label: s.later,
              icon: listIcon(Clock),
              hue: "steel",
              onPress: () => {
                rememberAnswer("copy");
                setRevisited(undefined);
              },
            },
          ]),
  };

  return {
    // Un agent installé pendant ce temps se trouve ici.
    actions:
      current === "agent"
        ? [
            {
              id: "check",
              label: s.check,
              icon: listIcon(RefreshCw),
              isDisabled: ALL_PROVIDERS.some((provider) => probes[provider]?.status === "loading"),
              onPress: checkHarnesses,
            },
          ]
        : [],
    sections: [
      {
        id: "steps",
        content: (
          <ProgressIndicator
            label={t.rubrics.labels.start}
            current={current}
            steps={STEPS.map((id) => ({ id, title: s.steps[id], ...(done[id] ? { status: "done" as const } : {}) }))}
            onSelect={(id) => setRevisited(id as StepId)}
          />
        ),
      },
      {
        id: "question",
        title: s.ask[current],
        // Une réponse pas encore connue : la question attend, elle ne se pose pas à tort.
        isLoading: done[current] === undefined && current !== "agent",
        content: (
          <Stack gap={24}>
            {answers[current]()}
            {current === "module" || revisited ? (
              <Stack direction="row" gap={8}>
                {current === "module" ? <Button onPress={discover}>{s.allModules}</Button> : null}
                {revisited ? (
                  <Button variant="primary" icon={listIcon(ArrowRight)} onPress={() => setRevisited(undefined)}>
                    {s.next}
                  </Button>
                ) : null}
              </Stack>
            ) : null}
            {actions.elements}
          </Stack>
        ),
      },
    ],
  };
}
