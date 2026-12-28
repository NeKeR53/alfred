/**
 * Suivi, à droite de la conversation d’un agent (AP-108, docs/agents-et-pastille.md), sur `ActivityPanel` de socle-ui :
 * ce qui tourne, ce qui arrive, ce qui a été produit, dans une seule liste. Ses réglages sont sur sa fiche
 * (`AgentProfile.tsx`), le plan de la réponse sur la saisie.
 *
 * Chaque agent ne montre que son travail, Alfred compris (AP-115) : une mission se suit chez l’agent qui la mène. Alfred
 * garde les questions de tous, avec le nom de leur agent. L’échec d’une automatisation d’un autre agent se dit par une
 * notification (`supervision.ts`) et se lit chez cet agent : il n’entre pas dans cette liste.
 * Les fichiers sont ceux de la dernière demande. Aucune différence Git, pour aucun agent (demande d’Alexandre, 2026-12-22).
 *
 * Chemin de chargement : la conversation, ses tâches et ses fichiers sont déjà en mémoire et s’affichent sans attendre ;
 * les missions (`agentPanelData.ts`), les activités et les automatisations se lisent en parallèle et remplissent la liste
 * à leur arrivée. Une panne se dit en tête, avec « Réessayer ».
 */
import { useLayoutEffect, useState } from "react";
import { ActivityPanel, Alert, type BackgroundTask, Stack, Text, type UpcomingRun } from "socle-ui";
import { useShallow } from "zustand/react/shallow";
import { useT } from "../../../i18n";
import { errorMessage } from "../../../lib/errors";
import { useRetain } from "../../../shell/domainStore";
import { notify } from "../../../shell/notifications";
import { runAutomation } from "../../activity/actions";
import { openActivity } from "../../activity/open";
import { rhythmLabel } from "../../activity/track";
import { openConversation } from "../../automations/agentRuns";
import { fromSpace } from "../../automations/model";
import { automationsStore } from "../../automations/store";
import { type ActivitiesView, stopActivity, stopTask } from "../../pill/activities";
import { forgetQuestion, revealQuestion } from "../../pill/api";
import { pillViewStore } from "../../pill/waiting";
import { automationsOf } from "../../roster/automationsOf";
import { ALFRED_AGENT, BUILDER_AGENT } from "../../roster/store";
import { useConversationTasks } from "../ConversationList";
import { openFileTab, useShownFile } from "../conversationViews";
import { imageFileType, loadConversationImage } from "../lib/chatImages";
import { conversationFileName, conversationFilePath } from "../lib/conversationFileKinds";
import { useMinute } from "../minute";
import { listedConversations } from "../pageOrigin";
import { passagesOf } from "../passages";
import { stopPassage, told } from "../stopWork";
import { useAgents } from "../store";
import { useLoadedImages } from "../transcript/LoadedImage";
import { latestFiles, latestFilesUntil } from "../transcript/turnFiles";
import { useWatches, WatchModal } from "../watches";
import { type ExchangeKind, failed, value } from "./agentPanelData";
import { automationError, openRuns } from "./automationLine";
import { exchangeKindLabel, exchangeStatus, exchangeStatusLabel, isOpenMission } from "./exchanges";
import { isOwnWorker, useAgentPanel, useOpenAgent, useRunningWork, useWaitingQuestions } from "./openAgent";
import { Unread } from "./Unread";

/** Automatisations montrées ; Alfred en montre moins. Celles en échec s’ajoutent toujours. */
const SHOWN_UPCOMING = 5;
const SHOWN_UPCOMING_OF_ALFRED = 3;

/** Missions que l’agent mène lui-même ; les autres se suivent chez l’agent qui les mène. */
const LED_HERE: readonly ExchangeKind[] = ["missionReceived", "missionRequestedFor"];

/** Relève l’heure quand `until` passe, à la minute près ; rien ne se redessine d’ici là. */
function useDeadline(until: number | undefined, setNow: (now: number) => void) {
  // Avant le dessin : un fichier expiré pendant qu’on regardait un autre agent ne paraît pas.
  useLayoutEffect(() => {
    if (until === undefined) return;
    const check = () => {
      if (Date.now() >= until) setNow(Date.now());
    };
    check();
    return useMinute.subscribe(check);
  }, [until, setNow]);
}

/** Fichiers de la dernière demande, le plus récent d’abord ; une image se montre elle-même. */
function useProducedFiles(conversation: string | undefined) {
  // L’heure est un état : lue pendant l’affichage, elle y serait figée par React Compiler.
  const [now, setNow] = useState(() => Date.now());
  const files = useAgents(
    useShallow((state) => latestFiles(conversation ? state.loaded[conversation] : undefined, now)),
  );
  useDeadline(
    useAgents((state) => latestFilesUntil(conversation ? state.loaded[conversation] : undefined, now)),
    setNow,
  );
  const cwd = useAgents((state) => (conversation ? state.loaded[conversation]?.cwd : undefined)) ?? "";
  const load = (reference: string) => loadConversationImage(cwd, reference);
  const { source } = useLoadedImages(
    files.filter((file) => imageFileType(conversationFileName(file))),
    load,
  );
  const shown = useShownFile(conversation);
  return files.map((file) => {
    const { src } = imageFileType(conversationFileName(file)) ? source(file) : {};
    return {
      id: conversationFilePath(file),
      name: conversationFileName(file),
      ...(src ? { src } : {}),
      isSelected: shown === conversationFilePath(file),
      onPress: () => void (conversation && openFileTab(conversation, file)),
    };
  });
}

/** Questions qui attendent l’utilisateur dans la pastille, parfois fermée par Échap : « Voir » ramène la carte. */
function Questions({ questions }: { questions: readonly { id: string; question: string; name?: string }[] }) {
  const p = useT().agentPanel;
  const attempt = (action: Promise<unknown>) =>
    void action.catch((error: unknown) =>
      notify({ title: p.now.questionGone, description: errorMessage(error), tone: "error" }),
    );
  return questions.map(({ id, question, name }) => (
    <Alert
      key={id}
      tone="warning"
      {...(name ? { title: name } : {})}
      action={{ label: p.now.see, onPress: () => attempt(revealQuestion(id)) }}
      onDismiss={() => attempt(forgetQuestion(id))}
    >
      {question}
    </Alert>
  ));
}

export function AgentActivity() {
  const t = useT();
  const p = t.agentPanel;
  const agent = useOpenAgent();
  const { agents, card, thread, activeId, headers, ownerOf } = agent;
  const isAlfred = card.id === ALFRED_AGENT;
  const { data, error, retry } = useAgentPanel(card.id, thread?.id);
  const work = useRunningWork(data);
  const open = useAgents((state) => state.open);
  const { rows, modal } = useConversationTasks(activeId, listedConversations(headers), open);
  const files = useProducedFiles(activeId);
  const questions = useWaitingQuestions(agent).filter((asked) => isAlfred || asked.agent === card.id);
  const questionsError = pillViewStore.useStore((state) => (state.data ? undefined : state.error));

  // Relances que cette conversation attend : à droite seulement, jamais au-dessus de la saisie.
  const { watches, error: watchesError, retry: retryWatches } = useWatches(activeId ?? undefined);
  const [watchId, setWatchId] = useState<string>();
  const watch = watches.find(({ id }) => id === watchId);

  useRetain(automationsStore);
  const items = automationsStore.useStore(useShallow((state) => automationsOf(card.id, state.data?.automations ?? [])));
  const automationsRead = automationsStore.useStore((state) => Boolean(state.data));
  const automationsError = automationsStore.useStore((state) => (state.data ? undefined : state.error));
  const automated = card.id !== BUILDER_AGENT;

  const nameOf = (id: string | undefined) => agents.find((known) => known.id === id)?.name;

  // Activités de cet agent, puis ses autres conversations au travail. La réponse en cours de cette conversation n’y est
  // pas : elle se lit et s’arrête à gauche. Une écoute sans conversation est à Alfred.
  const leaderOf = ({ open: opens, source }: ActivitiesView["activities"][number]) => {
    const named = agents.find((known) => known.name === source)?.id;
    return opens?.kind === "conversation" ? (ownerOf(opens.target) ?? named) : (named ?? ALFRED_AGENT);
  };
  const activities = work.activities.filter((activity) => leaderOf(activity) === card.id);
  const targets = activities.flatMap((activity) =>
    activity.open?.kind === "conversation" ? [activity.open.target] : [],
  );
  const listed = new Set([
    ...(activeId ? [activeId] : []),
    ...targets,
    ...headers.filter((header) => activeId && header.parent === activeId).map((header) => header.id),
  ]);
  const others = (work.workers ?? [])
    .filter((worker) => isOwnWorker(card.id, worker.id))
    .flatMap((worker) => worker.tasks ?? [])
    .filter((task) => !listed.has(task.conversation));
  const busy = [...listed, ...others.map((task) => task.conversation)];
  const passages = automated
    ? passagesOf(
        items,
        undefined,
        busy.map((id) => ({ id, lastStatus: "running" as const })),
      )
    : [];
  const missions = (value(data?.exchanges)?.items ?? []).filter(
    // Une mission confiée à un autre agent se suit chez lui, pas ici.
    (line) => isOpenMission(line) && line.kind !== "missionConfided",
  );
  const works: BackgroundTask[] = [
    ...rows.running,
    ...activities.map((activity) => ({
      id: `activity:${activity.id}`,
      title: activity.label,
      startedAt: activity.startedAt,
      ...(activity.detail ? { step: activity.detail } : {}),
      ...(activity.stoppable ? { onStop: () => told(() => stopActivity(activity.id)) } : {}),
    })),
    ...others.map((task) => ({
      id: `conversation:${task.conversation}`,
      title: task.title || nameOf(card.id) || card.name,
      step: task.step,
      startedAt: task.startedAt,
      onStop: () => told(() => stopTask(task.conversation)),
      onOpen: () => void openConversation(task.conversation),
    })),
    ...passages.map((passage) => ({
      id: `passage:${passage.id}`,
      title: passage.name,
      startedAt: passage.startedAt,
      ...(passage.trigger ? { step: passage.trigger } : {}),
      onStop: () => stopPassage(passage.id),
    })),
  ];
  // Une mission en cours est d’ordinaire la conversation qui travaille : elle ne se dit que si rien d’autre ne la montre.
  // Celle qu’un autre mène n’est pas à lui.
  const hidden =
    others.length || activities.length
      ? []
      : missions.filter((line) => exchangeStatus(line) === "running" && LED_HERE.includes(line.kind));
  const tasks = [
    ...works,
    ...hidden.map((line) => ({
      id: `mission:${line.id}`,
      title: line.text,
      step: exchangeKindLabel(line),
      startedAt: line.at,
    })),
  ];

  // Ce qui arrive. En pause, une automatisation n’arrive pas : elle est sur la fiche, sauf si elle est à corriger.
  const upcoming: UpcomingRun[] = [
    ...watches.map(({ id, label, deadline }) => ({
      id: `watch:${id}`,
      title: t.agent.watches.title(label),
      at: deadline,
      onOpen: () => setWatchId(id),
    })),
    ...missions
      .filter((line) => exchangeStatus(line) !== "running")
      .map((line) => ({
        id: `mission:${line.id}`,
        title: line.text,
        meta: exchangeStatusLabel(line) ?? "",
      })),
    ...(automated ? items : [])
      .map((item) => fromSpace(item))
      .flatMap((automation) => {
        const broken = automationError(automation);
        const paused = automation.status === "paused";
        if (automation.running || automation.status === "done" || (paused && !broken)) return [];
        const next = automation.nextRunAt && !paused ? Date.parse(automation.nextRunAt) : undefined;
        return [
          {
            id: automation.key,
            title: automation.name,
            ...(next ? { at: next } : { meta: paused ? p.paused : rhythmLabel(automation) }),
            ...(broken ? { error: broken } : {}),
            // À l’écoute, elle tourne déjà ; arrêtée (A-36), elle ne part plus.
            ...(automation.can.run && !automation.listeningSince ? { onRun: () => runAutomation(automation) } : {}),
            onOpen: () => openRuns(automation),
          },
        ];
      }),
  ];

  // Une relance n’est nulle part ailleurs : elle reste montrée, même après plusieurs automatisations.
  const lastWatch = Math.max(0, ...watches.map(({ deadline }) => deadline));
  const upToWatch = upcoming.filter(({ at }) => at !== undefined && Number(at) <= lastWatch).length;
  const maxUpcoming = Math.max(isAlfred ? SHOWN_UPCOMING_OF_ALFRED : SHOWN_UPCOMING, upToWatch);

  const missionsError = failed(data?.exchanges) ?? (data ? undefined : error);
  const unread = [
    ...(missionsError ? [{ title: p.notRead.work, reason: missionsError, onRetry: retry }] : []),
    ...(automationsError && automated
      ? [
          {
            title: p.notRead.automations,
            reason: automationsError,
            onRetry: () => void automationsStore.refresh(),
          },
        ]
      : []),
    ...(watchesError ? [{ title: t.agent.watches.unread, reason: watchesError, onRetry: retryWatches }] : []),
    ...(questionsError
      ? [{ title: p.notRead.questions, reason: questionsError, onRetry: () => void pillViewStore.refresh() }]
      : []),
  ];
  const reading = !data || (automated && !automationsRead);
  // Rien à montrer, et tout n’est pas lu : le suivi ne dit pas encore qu’il n’y a rien.
  const waiting = reading && !unread.length && !tasks.length && !upcoming.length && !files.length && !rows.finished;
  const notice =
    unread.length || questions.length ? (
      <Stack gap={8}>
        {unread.map((part) => (
          <Unread key={part.title} {...part} />
        ))}
        <Questions
          questions={questions.map(({ id, question, agent: asker }) => {
            const name = asker === card.id ? undefined : nameOf(asker);
            return { id, question, ...(name ? { name } : {}) };
          })}
        />
      </Stack>
    ) : waiting ? (
      <Stack role="status">
        <Text tone="muted">{t.common.loading}</Text>
      </Stack>
    ) : undefined;

  return (
    <>
      <ActivityPanel
        tasks={tasks}
        history={rows.history}
        finished={rows.finished}
        failed={rows.failed}
        upcoming={upcoming}
        maxUpcoming={maxUpcoming}
        onSeeAllUpcoming={() => openActivity({ tab: "track" })}
        files={files}
        {...(notice ? { notice } : {})}
      />
      {modal}
      {watch ? <WatchModal watch={watch} onClose={() => setWatchId(undefined)} /> : null}
    </>
  );
}
