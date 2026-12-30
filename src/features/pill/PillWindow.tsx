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
import { useAppearanceStore } from "../../shell/appearance";
import { soclePlatform } from "../../shell/socle";
import { meterOf } from "../meetings/light";
import { useSpaceAccent } from "./accent";
import { useActivities } from "./activities";
import {
  answerCard,
  hushVoice,
  openAgentThread,
  openCard,
  pickItem,
  pressTool,
  replyTo,
  run,
  seeContent,
  shutCard,
  stopWork,
} from "./cardActions";
import { agentCard, cardOf, picturesOf } from "./cards";
import {
  bringFront,
  cancelMeetingReply,
  chooseAgent,
  closeAllCards,
  closeSurface,
  listStack,
  openConversation,
  openPillMenu,
  pillRests,
  pressIcon,
  readMessage,
  sayMeetingReply,
  sendDictation,
  setAreas,
  setHomeAgents,
  setIconAccent,
  stopMeeting,
  submitText,
  undoAction,
  writeInCard,
  writeInstead,
} from "./core";
import { noticeId } from "./notices";
import { escapePill, usePill } from "./store";
import { checkRow, useSuite } from "./suite";
import { teamOf, WORKER_AGENT } from "./team";
import { usePictures } from "./usePictures";
import { agentsOf, type Said, TOOL, wordsOf, worksNow } from "./words";

function onTool(id: string) {
  const { phase } = usePill.getState().view;
  if (usePill.getState().error) usePill.setState({ error: null });
  else if (id === TOOL.meetingSay) run(sayMeetingReply());
  else if (id === TOOL.meetingCancel) run(cancelMeetingReply());
  else if (id === TOOL.send) run(sendDictation());
  else if (id === TOOL.write) run(writeInstead());
  else if (id === TOOL.silence) hushVoice();
  else if (id === TOOL.open) run(openConversation("conversation" in phase ? phase.conversation : undefined));
  else if (phase.kind === "meeting") run(cancelMeetingReply());
  else run(closeSurface("message"));
}

const isMac = soclePlatform() === "macos";
const onFront = (id: string) => run(bringFront(id));
const onList = (open: boolean) => run(listStack(open));
const onCloseAll = () => run(closeAllCards());
const onField = () => run(writeInCard());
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
  const agentsLayout = useAppearanceStore((state) => state.agentsLayout);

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

  const { cards, stack } = view;
  const suite = useSuite();
  // Les images de la carte de devant, ou de toutes dans la liste.
  const looked = stack?.list ? cards : cards.filter((notice) => noticeId(notice) === stack?.front);
  const pictures = usePictures(stack ? looked.flatMap(picturesOf) : []);
  const drawn = {
    team,
    labels,
    isMac,
    copied: stack?.copied,
    pictures,
    putAway: view.putAway,
    suite,
  };
  const plan = stack?.agent ? agentCard(stack.agent, drawn) : null;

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
    tool: onTool,
    agent: (id) => run(chooseAgent(id)),
    openAgent: (id) => openAgentThread(team.agents, id),
    stop: (id) => void stopWork(team.agents, id),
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
      agentsLayout={agentsLayout}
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
            team: { agents, onAgent: on.agent, onAgentOpen: on.openAgent, onAgentTool: on.stop },
            count: view.awaiting,
            onFaceMenu: onMenu,
          }
        : {})}
      stack={{
        cards: cards.map((notice) => cardOf(notice, drawn)),
        isOpen: stack !== undefined && place.visible,
        isList: stack?.list === true,
        hasKeyboard: stack?.keys === true,
        ...(stack?.front ? { front: stack.front } : {}),
        ...(plan ? { agent: { id: plan.id, card: plan } } : {}),
        onFront,
        onList,
        onClose: shutCard,
        onCloseAll,
        onAnswer: answerCard,
        onOpen: openCard,
        onSee: seeContent,
        onItem: pickItem,
        onCheck: checkRow,
        onReply: (card, answer, words) => replyTo(card, answer, words, team.agents),
        onTool: (card, tool, file) => pressTool(card, tool, file, team.agents),
        onField,
      }}
      onFace={on.press}
      onTool={onTool}
      onDismiss={escapePill}
      onAreas={onAreas}
      isPointerAway={away}
      onRest={onRest}
    />
  );
}
