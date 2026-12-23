/**
 * Fenêtre de la pastille (AP-103) : une scène transparente autour de l’icône d’Alfred près de l’heure. `Companion` de
 * socle-ui y dessine un seul état à la fois (`words.tsx`), puis rentre dans l’icône. Le cœur tient l’état, la place et
 * l’icône ; cette fenêtre affiche, et lui dit ce que fait l’utilisateur.
 *
 * Chemin de chargement : la fenêtre se charge cachée au démarrage. Le cœur donne la place, puis montre la fenêtre ; la
 * page joue ses animations à partir de là. Au repos elle ne dessine rien : l’icône tourne sans elle. Quand Alfred vit
 * dans la barre (AP-126), la fenêtre reste là : son visage et ses agents sont en ligne, avec ce qui est déjà connu.
 */
import { useEffect, useState } from "react";
import { Companion, type CompanionArea, Tuxedo } from "socle-ui";
import { useT } from "../../i18n";
import { meterOf } from "../meetings/meter";
import { stopSpeaking } from "../voice/api";
import { useSpaceAccent } from "./accent";
import { openActivity, stopActivity, stopTask, useActivities } from "./activities";
import {
  answerAction,
  answerChoice,
  answerItem,
  approveItem,
  cancelMeetingReply,
  changeItem,
  closeSurface,
  openAgent,
  openAnnounced,
  openConversation,
  openPillMenu,
  type PillQuestion,
  pillRests,
  pressIcon,
  readMessage,
  sayMeetingReply,
  sendDictation,
  setAreas,
  setHomeAgents,
  setIconAccent,
  showItem,
  silenceLive,
  stopLive,
  stopMeeting,
  submitText,
  undoAction,
  writeInstead,
} from "./api";
import { escapePill, sayError, usePill } from "./store";
import { type PillAgent, teamOf, WORKER_AGENT } from "./team";
import { ANSWER, agentsOf, OWN_WORK, type Said, TOOL, wordsOf, worksNow } from "./words";

/** Fait la commande ; un refus se dit dans la pastille. */
const run = (command: Promise<unknown>) => void command.catch(sayError);
/** La voix se coupe, ou le cœur se tait déjà : rien à dire à l’utilisateur. */
const quiet = (command: Promise<unknown>) =>
  void command.catch((error: unknown) => console.warn("Voix non coupée :", error));

function onTool(id: string) {
  const { phase } = usePill.getState().view;
  if (usePill.getState().error) usePill.setState({ error: null });
  else if (id === TOOL.meetingSay) run(sayMeetingReply());
  else if (id === TOOL.meetingCancel) run(cancelMeetingReply());
  else if (id === TOOL.send) run(sendDictation());
  else if (id === TOOL.write) run(writeInstead());
  else if (id === TOOL.endLive) run(stopLive());
  else if (id === TOOL.silenceLive) quiet(silenceLive());
  else if (id === TOOL.silence) {
    usePill.setState({ speaking: false });
    quiet(stopSpeaking());
  } else if (id === TOOL.open)
    run(
      openAnnounced(
        "content" in phase ? phase.content : undefined,
        "conversation" in phase ? phase.conversation : undefined,
      ),
    );
  else if (phase.kind === "meeting") run(cancelMeetingReply());
  else run(closeSurface("message"));
}

function onAnswer(question: PillQuestion, id: string) {
  const item = question.items[0]?.id ?? "";
  if (id === ANSWER.see) run(openConversation(question.conversation));
  else if (id === ANSWER.approve) run(approveItem(question.id, item));
  else if (id === ANSWER.show) run(showItem(question.id));
  else if (id === ANSWER.change) run(changeItem(question.id, item));
  else if (id === ANSWER.later) run(closeSurface("question"));
  else run(answerAction(question.id, id));
}

/** Un élément qui a un contenu se montre en grand ; sinon, le prendre est la réponse. */
function onItem(question: PillQuestion, id: string) {
  const item = question.items.find((one) => one.id === id);
  if (!item) run(answerChoice(question.id, id));
  else if (item.show) run(showItem(question.id, id));
  else run(answerItem(question.id, id));
}

/** « Arrêter » : un refus se dit, le travail reste. */
async function halt(stops: Promise<{ stopped: boolean; message?: string | null }>[], refused: string) {
  for (const stop of stops) {
    try {
      const answer = await stop;
      if (answer && (!answer.stopped || answer.message)) sayError(answer.message || refused);
    } catch (error) {
      sayError(error);
    }
  }
}

function onAgent(agents: readonly PillAgent[], id: string) {
  if (id.startsWith(OWN_WORK)) return run(openActivity(id.slice(OWN_WORK.length)));
  // Un worker n’a pas de fil à lui : sa tâche s’ouvre.
  const task = id === WORKER_AGENT ? agents.find((agent) => agent.id === id)?.tasks[0] : undefined;
  run(task ? openConversation(task.conversation) : openAgent(id));
}

const onStopMeeting = () => run(stopMeeting());

const onAreas = (areas: readonly CompanionArea[]) =>
  void setAreas(areas).catch((error: unknown) => console.warn("Zones de la souris non dites :", error));
const onMenu = () => run(openPillMenu());
const onRest = () => void pillRests().catch((error: unknown) => console.warn("Pastille non cachée :", error));

export function PillWindow() {
  const t = useT();
  const labels = t.pill;
  const view = usePill((state) => state.view);
  const place = usePill((state) => state.place);
  const away = usePill((state) => state.away);
  const error = usePill((state) => state.error);
  const level = usePill((state) => state.level);
  const transcript = usePill((state) => state.transcript);
  const speaking = usePill((state) => state.speaking);
  const muted = usePill((state) => state.muted);
  const sheet = usePill((state) => state.sheet);
  const activities = useActivities((state) => state.view);
  const roster = useActivities((state) => state.roster);
  const [text, setText] = useState("");
  const accent = useSpaceAccent();

  useEffect(() => usePill.getState().bind(), []);
  useEffect(() => useActivities.getState().bind(), []);
  useEffect(() => {
    setIconAccent(accent).catch((error: unknown) => console.warn("Accent de l’icône non dit :", error));
  }, [accent]);

  const team = teamOf(activities, roster, labels.name);
  const agents = agentsOf(team, labels, view.sent?.agent);
  const count = agents.length;
  useEffect(() => {
    setHomeAgents(count).catch((error: unknown) => console.warn("Agents en ligne non dits :", error));
  }, [count]);

  if (!place) return null;
  const livesInBar = place.home !== undefined;
  // Dans la barre, ses agents se voient et se nomment eux-mêmes : au survol, il ne parle que de lui.
  const told =
    livesInBar && view.hover ? { ...team, agents: team.agents.filter((agent) => agent.id === WORKER_AGENT) } : team;
  const on: Said["on"] = {
    type: setText,
    submit: (words) => {
      setText("");
      run(submitText(words));
    },
    undo: (id) => run(undoAction(id)),
    read: () => run(readMessage()),
    show: (question, item) => run(showItem(question, item)),
    item: onItem,
    answer: onAnswer,
    closeQuestion: () => run(closeSurface("question")),
    tool: onTool,
    agent: (id) => onAgent(team.agents, id),
    stop: (id) => {
      const tasks = team.agents.find((agent) => agent.id === id)?.tasks ?? [];
      void halt(
        id.startsWith(OWN_WORK)
          ? [stopActivity(id.slice(OWN_WORK.length))]
          : tasks.map((task) => (task.activity ? stopActivity(task.activity) : stopTask(task.conversation))),
        labels.activities.stopFailed,
      );
    },
    press: () => run(pressIcon()),
  };
  // Cachée, la fenêtre ne montre rien : le premier mot se déroule quand elle est à l’écran.
  const state = place.visible
    ? wordsOf({
        view,
        error,
        transcript,
        ...(level === undefined ? {} : { level }),
        speaking,
        hush: muted ? labels.muted[muted] : null,
        sheet,
        team: told,
        text,
        labels,
        stopVoice: t.voice.stopVoice,
        on,
      })
    : { kind: "rest" as const };
  return (
    <Companion
      name={labels.name}
      place={place}
      state={state}
      {...(view.recording
        ? {
            recording: {
              phase: view.recording.phase,
              meter: meterOf(view.recording.meeting),
              label: t.meetings.recording(view.recording.title || t.meetings.untitled),
              onStop: onStopMeeting,
            },
          }
        : {})}
      {...(muted ? { face: <Tuxedo isBarred /> } : {})}
      // Chez lui dans la barre, son anneau tourne aussi au repos : rien d’autre ne dit qu’il travaille.
      isWorking={worksNow(livesInBar ? { ...view, agents: true } : view, team)}
      {...(livesInBar
        ? {
            team: { agents, onAgent: on.agent, onAgentTool: on.stop },
            hasNews: view.news !== undefined || view.pending > 0,
            onFaceMenu: onMenu,
          }
        : {})}
      onFace={on.press}
      onTool={onTool}
      onDismiss={escapePill}
      onAreas={onAreas}
      isPointerAway={away}
      onRest={onRest}
    />
  );
}
