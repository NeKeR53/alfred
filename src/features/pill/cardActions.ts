/**
 * Les gestes des cartes de la pile (AP-130). Chacun part au cœur, qui range la carte et rend la vue suivante ; un refus se
 * dit dans la pastille. Répondre ou ouvrir un fichier range la carte ; copier la laisse.
 */
import { messages } from "../../i18n";
import { stopSpeaking } from "../voice/light";
import { openActivity, stopActivity, stopTask } from "./activities";
import { openAnnounced } from "./announced";
import { ANSWER, CARD_TOOL, CHOICE, pathsOf, proposalOf } from "./cards";
import {
  answerAction,
  answerChoice,
  answerItem,
  answerText,
  approveItem,
  chooseAgent,
  closeCard,
  copyFiles,
  copyText,
  openAgent,
  openConversation,
  openFile,
  openNews,
  type PillNotice,
  revealFile,
  showItem,
  tellAgent,
} from "./core";
import { noticeId } from "./notices";
import { run } from "./run";

export { run };

import { sayError, usePill } from "./store";
import { answerSuite, showReport } from "./suite";
import { type PillAgent, WORKER_AGENT } from "./team";
import { OWN_WORK } from "./words";

/** La voix se coupe, ou le cœur se tait déjà : rien à dire à l’utilisateur. */
export const quiet = (command: Promise<unknown>) =>
  void command.catch((error: unknown) => console.warn("Voix non coupée :", error));

/** « Arrêter la voix » : le bouton part tout de suite. */
export function hushVoice() {
  usePill.setState({ speaking: false });
  quiet(stopSpeaking());
}

function noticeOf(id: string): PillNotice | undefined {
  const { cards, putAway } = usePill.getState().view;
  const question = putAway?.find((one) => one.id === id);
  return cards.find((notice) => noticeId(notice) === id) ?? (question && { card: "question", question });
}

/** La carte d’un agent, choisie : elle-même, ou l’accord qu’elle montre encore. */
function isAgentCard(id: string): boolean {
  const { stack, putAway } = usePill.getState().view;
  return stack?.agent !== undefined && (stack.agent === id || Boolean(putAway?.some((one) => one.id === id)));
}

/** La carte, en plus grand, au centre : jamais la grande fenêtre (AP-149, AP-155). Ses contenus ont leur lien (AP-163). */
function see(notice: PillNotice) {
  if (notice.card === "question") return run(showItem(notice.question.id, ""));
  if (notice.content) return run(openAnnounced(notice.content));
  // Une réunion est nommée par sa conversation, et le cœur la montre en grand. Sinon, le texte de la carte, entier.
  run(notice.conversation.startsWith("meeting:") ? openConversation(notice.conversation) : openNews(noticeId(notice)));
}

/** Ouvert dans son application, le fichier est vu : sa carte se range. */
async function openOut(notice: PillNotice, path: string) {
  await openFile(path);
  if (pathsOf(notice).length === 1) await closeCard(noticeId(notice));
}

export function answerCard(id: string, answer: string) {
  const notice = noticeOf(id);
  if (!notice) return;
  if (notice.card === "news" && notice.suite && answerSuite(id, notice.suite, answer)) return;
  if (answer === ANSWER.see) return see(notice);
  if (notice.card === "question") {
    const { question } = notice;
    const proposal = answer === ANSWER.approve ? proposalOf(question) : null;
    if (proposal) return run(approveItem(question.id, proposal.item));
    if (answer.startsWith(CHOICE)) return run(answerChoice(question.id, answer.slice(CHOICE.length)));
    return run(answerAction(question.id, answer));
  }
  const paths = pathsOf(notice);
  if (answer === ANSWER.open && paths[0]) run(openOut(notice, paths[0]));
  else if (answer === ANSWER.copyAll) run(copyFiles(paths, id));
  else if (answer === ANSWER.go) run(openConversation(notice.conversation));
  else if (answer === ANSWER.retry)
    run(tellAgent(notice.conversation, messages().pill.cards.retryWords).then(() => closeCard(id)));
}

/** Une ligne d’une question : son contenu se montre, sinon la prendre est la réponse. */
export function pickItem(id: string, item: string) {
  const notice = noticeOf(id);
  if (notice?.card !== "question") return;
  const { question } = notice;
  const known = question.items.find((one) => one.id === item);
  if (!known) run(answerChoice(id, item));
  else if (known.show) run(showItem(id, item));
  else run(answerItem(id, item));
}

/** À qui parle la carte d’un agent. Un worker n’a pas de fil à lui : sa tâche le remplace. */
function targetOf(agent: PillAgent): string | undefined {
  return agent.id === WORKER_AGENT ? agent.tasks[0]?.conversation : `agent:${agent.id}`;
}

export function replyTo(id: string, answer: string, text: string, agents: readonly PillAgent[]) {
  const agent = agents.find((one) => one.id === id);
  const target = agent && targetOf(agent);
  if (target) return run(tellAgent(target, text));
  const notice = noticeOf(id);
  if (!notice) return;
  if (notice.card === "news") return run(tellAgent(notice.conversation, text).then(() => closeCard(id)));
  const { question } = notice;
  run(answerText(question.id, text, answer === ANSWER.change ? question.items[0]?.id : undefined));
}

/** L’application s’ouvre sur la conversation d’un agent, ou sur ce que mène Alfred. */
export function openAgentThread(agents: readonly PillAgent[], id: string) {
  if (id.startsWith(OWN_WORK)) return run(openActivity(id.slice(OWN_WORK.length)));
  const agent = agents.find((one) => one.id === id);
  const target = agent && targetOf(agent);
  run(agent?.id === WORKER_AGENT && target ? openConversation(target) : openAgent(id));
}

/** « Arrêter » : un refus se dit, le travail reste. */
export async function stopWork(agents: readonly PillAgent[], id: string) {
  const tasks = agents.find((agent) => agent.id === id)?.tasks ?? [];
  const stops = id.startsWith(OWN_WORK)
    ? [stopActivity(id.slice(OWN_WORK.length))]
    : tasks.map((task) => (task.activity ? stopActivity(task.activity) : stopTask(task.conversation)));
  for (const stop of stops) {
    try {
      const answer = await stop;
      if (answer && (!answer.stopped || answer.message))
        sayError(answer.message || messages().pill.activities.stopFailed);
    } catch (error) {
      sayError(error);
    }
  }
}

export function pressTool(id: string, tool: string, file: string | undefined, agents: readonly PillAgent[]) {
  const chosen = usePill.getState().view.stack?.agent;
  if (chosen === id) {
    if (tool === CARD_TOOL.stop) void stopWork(agents, id);
    else openAgentThread(agents, id);
    return;
  }
  const notice = noticeOf(id);
  if (!notice) return;
  if (notice.card === "news" && notice.suite) return showReport(id, false);
  if (notice.card === "question") return run(openConversation(notice.question.conversation));
  const paths = pathsOf(notice);
  const path = file ?? paths[0];
  if (tool === CARD_TOOL.talk) run(openConversation(notice.conversation));
  else if (tool === CARD_TOOL.copy)
    run(
      file
        ? copyFiles([file], `${id}\n${file}`)
        : paths.length > 0
          ? copyFiles(paths, id)
          : copyText([notice.title, notice.text].filter(Boolean).join("\n"), id),
    );
  else if (path) run(tool === CARD_TOOL.open ? openOut(notice, path) : revealFile(path));
}

/** × : la carte d’un agent se referme, une question est traitée, une nouvelle est lue. */
export const shutCard = (id: string) => {
  const chosen = usePill.getState().view.stack?.agent;
  run(chosen && isAgentCard(id) ? chooseAgent(chosen) : closeCard(id));
};

/** Un lien du texte (AP-163) : ce contenu s’ouvre au centre, et la carte se ferme derrière lui (AP-162). */
export function seeContent(id: string, item: string) {
  const notice = noticeOf(id);
  if (notice?.card === "question") run(showItem(id, item));
  else if (notice?.content) run(openAnnounced(notice.content, undefined, item));
}

/** L’icône d’ouverture d’une carte, ou la touche V. */
export const openCard = (id: string) => answerCard(id, ANSWER.see);
