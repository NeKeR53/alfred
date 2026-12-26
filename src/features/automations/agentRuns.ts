/**
 * Passages agentiques des automatisations. Rust prépare le passage et le demande à la coquille
 * (`automation:agent`) ; la coquille envoie la consigne et les données du déclencheur, attend la fin du tour, le
 * coupe à la durée maximale, et rend le dernier message de l’agent.
 *
 * - Conversation neuve (par défaut) : Rust a réservé son identifiant, son périmètre et son dossier ; la coquille la
 *   crée.
 * - Conversation existante, choisie par l’utilisateur (`existing`) : le message s’y ajoute, marqué « Depuis
 *   l’automatisation … ». Si l’agent y travaille, il attend son tour dans la file, sans couper le travail en cours.
 *   Le périmètre A-15 n’est posé que pendant le tour de l’automatisation (`automations.agentScope`), sauf pour une
 *   conversation de page, qui garde l’agent de sa page.
 * - Agent d’une page (`page`) : une conversation neuve de la page, comme celles qu’elle crée elle-même. Le cœur a figé
 *   l’agent de la page ; elle prend le modèle de la page (choix gardé pour la page, modèle réglé pour le module,
 *   modèle prévu par la page, puis « Dans les pages »), et un module secret n’a qu’un modèle secret. Son accord, son
 *   dossier, ses fonctions et ses skills sont ceux de la page à chaque session (`agentPages.authorize`).
 */
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke, onNativeEvent } from "../../lib/native";
import { useShell } from "../../shell/store";
import { isBackgroundWork, workAgent } from "../agent/backgroundWork";
import { AUTOMATION_TURN, type Conversation, lastAssistantText } from "../agent/model";
import { moduleOf, moduleRule } from "../agent/moduleModel";
import { loadPageChoice } from "../agent/pageChoices";
import { declaredModel, modelSummary, pageAgentModelOf } from "../agent/pageModel";
import { useAgentPreferences } from "../agent/panel/agentPreferences";
import { useAgents, waitForTurn } from "../agent/store";
import { openThread, runAutonomy } from "../agent/threadActions";
import { secretRefused } from "../aiModels/secret";
import { rosterStore } from "../roster/store";

/** Page dont l’agent tient une conversation neuve d’automatisation. */
export interface AgentRunPage {
  /** `module/page`. */
  reference: string;
  title: string;
  /** Harnais, modèle et effort prévus par la page (valeurs absentes : `null`). */
  declared?: { provider?: string | null; model?: string | null; effort?: string | null };
  document?: { id: string; title: string } | null;
}

export interface AgentRunRequest {
  requestId: string;
  conversation: string;
  automation: string;
  name: string;
  /** Conversation neuve : son dossier de travail. */
  cwd?: string;
  /** Conversation existante choisie par l’utilisateur, et son titre. */
  existing?: boolean;
  title?: string;
  /** Conversation existante d’une page : elle garde l’agent et le périmètre de sa page. */
  pageAgent?: boolean;
  /** Conversation neuve avec l’agent de cette page. */
  page?: AgentRunPage;
  text: string;
  context: unknown;
  /** Lancée par l’étape agent d’une action (A-21) : le contexte vient des étapes, pas seulement du déclencheur. */
  stepData?: boolean;
  maxMinutes: number;
  /**
   * Agent à fiche qui tient la conversation : celui que nomme l’étape agent (A-21), ou celui dont la fiche prend
   * cette automatisation pour déclencheur (AP-6).
   */
  agent?: string | null;
}

export interface AgentRunAnswer {
  conversation: string;
  /** `gone` : la conversation existante a été supprimée ou archivée. */
  status: "done" | "error" | "cancelled" | "timeout" | "gone";
  text: string;
  error?: string;
}

const handled = new Set<string>();

/** « Arrêter » demandé pour un passage (AP-66) : `stop` le coupe, `stopped` se résout quand il l’est. */
interface Halt {
  stopped: Promise<"stopped">;
  stop: () => void;
}
const halts = new Map<string, Halt>();

/** L’arrêt du passage de cette conversation, connu avant son lancement : un arrêt demandé tôt n’est pas perdu. */
function haltOf(conversation: string): Halt {
  const known = halts.get(conversation);
  if (known) return known;
  let stop = () => {};
  const stopped = new Promise<"stopped">((resolve) => {
    stop = () => resolve("stopped");
  });
  const halt = { stopped, stop };
  halts.set(conversation, halt);
  return halt;
}

/** Arrête le passage que cette fenêtre mène dans la conversation ; sans effet s’il n’est pas ici. */
export const haltPassage = (conversation: string) => halts.get(conversation)?.stop();

type Wait = (ms: number) => Promise<void>;
const sleep: Wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function triggerContext(context: unknown, fromStep = false) {
  if (context === null || context === undefined) return [];
  return [
    {
      id: crypto.randomUUID(),
      title: fromStep ? messages().automations.stepData : messages().automations.triggerData,
      text: typeof context === "string" ? context : JSON.stringify(context, null, 2),
    },
  ];
}

/** Marque du message posté dans une conversation existante. */
const automationMarker = (name: string) => messages().automations.marker(name);

/** Passage dans une conversation existante : le message attend son tour, puis le tour est suivi jusqu’à sa fin. */
async function runInExisting(request: AgentRunRequest, wait: Wait): Promise<AgentRunAnswer> {
  const id = request.conversation;
  const title = request.title ?? id;
  const gone = (why: string): AgentRunAnswer => ({
    conversation: id,
    status: "gone",
    text: "",
    error: messages().automations.runImpossible(title, why),
  });
  await useAgents
    .getState()
    .ensureLoaded(id)
    .catch(() => undefined);
  const conversation = useAgents.getState().loaded[id];
  if (!conversation) return gone(messages().automations.conversationDeleted);
  if (conversation.archived) return gone(messages().automations.conversationArchived);
  const messageId = `${AUTOMATION_TURN}${request.requestId}`;
  // Le périmètre A-15 est posé quand le tour de l’automatisation commence, et rendu à sa fin.
  let scoped = false;
  const scope = (on: boolean) =>
    invoke("automations.agentScope", { conversation: id, automation: request.automation, on }).catch(() => undefined);
  const stop = useAgents.subscribe((state) => {
    if (!scoped && !request.pageAgent && state.loaded[id]?.turns.at(-1)?.id === messageId) {
      scoped = true;
      void scope(true);
    }
  });
  // Le tour attendu est le sien : un tour de l’utilisateur peut finir avant.
  const ours = (async () => {
    for (;;) {
      const turn = await waitForTurn(id);
      if (turn.id === messageId) return turn;
      // Un message de l’utilisateur glissé dans le passage le prolonge : la fin de cette réponse est la sienne.
      const own = useAgents.getState().loaded[id]?.turns.find((item) => item.id === messageId);
      if (own && own.status !== "running") return turn;
    }
  })();
  try {
    await useAgents.getState().send(
      id,
      {
        text: `${automationMarker(request.name)} :\n\n${request.text}`,
        attachments: [],
        contexts: triggerContext(request.context, request.stepData),
        action: request.name,
      },
      { messageId },
    );
    const outcome = await Promise.race([
      ours,
      wait(request.maxMinutes * 60_000).then(() => "timeout" as const),
      haltOf(id).stopped,
    ]);
    if (outcome === "timeout" || outcome === "stopped") {
      // Encore dans la file : il en sort ; en cours : le tour de l’automatisation est arrêté.
      const store = useAgents.getState();
      if (!store.unqueue(id, messageId) && store.loaded[id]?.turns.at(-1)?.id === messageId)
        await store.cancel(id).catch(() => undefined);
      return { conversation: id, status: outcome === "stopped" ? "cancelled" : "timeout", text: "" };
    }
    const status = outcome.status === "error" ? "error" : outcome.status === "cancelled" ? "cancelled" : "done";
    return {
      conversation: id,
      status,
      text: lastAssistantText(outcome),
      ...(outcome.error ? { error: outcome.error } : {}),
    };
  } finally {
    stop();
    if (scoped) await scope(false);
  }
}

/** Envoie la consigne dans une conversation neuve, attend la fin du tour, et la coupe à la durée maximale. */
async function runNew(
  conversation: Conversation,
  request: AgentRunRequest,
  wait: Wait,
  contexts = triggerContext(request.context, request.stepData),
): Promise<AgentRunAnswer> {
  const done = waitForTurn(conversation.id);
  // Le même identifiant que dans une conversation existante : la pastille reconnaît le passage, qui a déjà son activité.
  await useAgents
    .getState()
    .send(
      conversation.id,
      { text: request.text, attachments: [], contexts },
      { messageId: `${AUTOMATION_TURN}${request.requestId}` },
    );
  const limit = wait(request.maxMinutes * 60_000).then(() => "timeout" as const);
  const outcome = await Promise.race([done, limit, haltOf(conversation.id).stopped]);
  if (outcome === "timeout" || outcome === "stopped") {
    await useAgents
      .getState()
      .cancel(conversation.id)
      .catch(() => undefined);
    return {
      conversation: conversation.id,
      status: outcome === "stopped" ? "cancelled" : "timeout",
      text: "",
    };
  }
  const status = outcome.status === "error" ? "error" : outcome.status === "cancelled" ? "cancelled" : "done";
  return {
    conversation: conversation.id,
    status,
    text: lastAssistantText(outcome),
    ...(outcome.error ? { error: outcome.error } : {}),
  };
}

/** Sans les valeurs `null` envoyées par le cœur : un harnais absent n’est pas un harnais faux. */
function declaredOf(declared: AgentRunPage["declared"]) {
  return declaredModel(
    Object.fromEntries(Object.entries(declared ?? {}).filter(([, value]) => value !== null && value !== undefined)),
  );
}

/** Conversation neuve de la page, avec le modèle que la page aurait pris pour elle. */
async function runPageAgent(request: AgentRunRequest, page: AgentRunPage, wait: Wait): Promise<AgentRunAnswer> {
  const fail = (error: unknown): AgentRunAnswer => ({
    conversation: request.conversation,
    status: "error",
    text: "",
    error: errorMessage(error),
  });
  let model: ReturnType<typeof pageAgentModelOf>;
  try {
    if (!useAgents.getState().ready) await useAgents.getState().load();
    const preferences = useAgentPreferences.getState();
    if (preferences.status !== "ready") await preferences.load();
    const module = moduleOf(page.reference);
    const rule = await moduleRule(module);
    model = pageAgentModelOf(
      useAgents.getState().defaults,
      useAgentPreferences.getState().values.pageModel,
      await loadPageChoice(page.reference),
      declaredOf(page.declared),
      rule,
    );
    // Module secret : aucun modèle secret disponible, le passage est refusé avant d’ouvrir quoi que ce soit.
    if (rule.allow && !rule.allow(model))
      throw secretRefused(module, messages().automations.notSecretModel(modelSummary(model)));
  } catch (error) {
    return fail(error);
  }
  const document = page.document ?? undefined;
  const conversation = useAgents.getState().create({
    id: request.conversation,
    title: messages().automations.conversationTitle(request.name),
    provider: model.provider,
    model: model.model,
    effort: model.effort,
    cwd: "",
    // Seulement dans son dossier : ailleurs, le harnais refuse sans demander (personne ne regarde).
    autonomy: "workspace",
    origin: { reference: page.reference, title: page.title, agent: true, ...(document ? { document } : {}) },
  });
  const contexts = [
    ...(document
      ? [
          {
            id: crypto.randomUUID(),
            title: messages().automations.pageDocument,
            text: messages().automations.pageDocumentText(document.title, document.id),
          },
        ]
      : []),
    ...triggerContext(request.context, request.stepData),
  ];
  return runNew(conversation, request, wait, contexts);
}

/** Lance la conversation demandée et rend son issue ; `wait` permet aux tests d’abréger la durée maximale. */
export async function runAgentRequest(request: AgentRunRequest, wait: Wait = sleep): Promise<AgentRunAnswer> {
  if (request.existing) return runInExisting(request, wait);
  if (request.page) return runPageAgent(request, request.page, wait);
  // Le mode se lit dans les fils : la liste d’abord, sans quoi une limite posée sur l’agent serait ignorée.
  if (!useAgents.getState().ready) await useAgents.getState().load();
  // Et dans les fiches (AP-100).
  if (request.agent && !rosterStore.useStore.getState().data) await rosterStore.refresh();
  const conversation = useAgents.getState().create({
    id: request.conversation,
    title: messages().automations.conversationTitle(request.name),
    cwd: request.cwd,
    // Le mode de l’agent, sinon celui d’Alfred (AP-68). Personne ne regarde : le cœur répond aux demandes d’accord du harnais.
    autonomy: runAutonomy(request.agent),
    origin: {
      reference: `automation:${request.automation}`,
      title: messages().automations.conversationOrigin(request.name),
    },
    ...(request.agent ? { agent: request.agent } : {}),
  });
  return runNew(conversation, request, wait);
}

/**
 * La conversation tourne-t-elle dans cette interface : un tour suivi ici, ou une file ici ? Seul l’état vivant de la
 * fenêtre compte : le dernier tour enregistré est « en cours » pour toutes les fenêtres, quelle que soit celle qui
 * le fait tourner.
 */
export function runsHere(id: string): boolean {
  const runtime = useAgents.getState().runtime[id];
  return runtime !== undefined && (runtime.status !== "idle" || runtime.queued.length > 0);
}

/** Cette fenêtre, pour le cœur : chacune y tient la liste de ses conversations qui tournent. */
const INTERFACE = crypto.randomUUID();

/** Dit au cœur quelles conversations tournent ici, à chaque changement. */
function reportRunning() {
  let told = "";
  const report = () => {
    const conversations = Object.keys(useAgents.getState().runtime).filter(runsHere).sort();
    const list = conversations.join("\n");
    if (list === told) return;
    told = list;
    void invoke("ui.running", { interface: INTERFACE, conversations }).catch((error: unknown) => {
      // Non dite : la prochaine fois, elle repart.
      told = "?";
      console.warn("Conversations en cours non remises au cœur :", error);
    });
  };
  useAgents.subscribe((state, before) => {
    if (state.runtime !== before.runtime) report();
  });
  report();
}

/** Délai laissé à l’interface qui fait tourner une conversation existante pour réserver la demande la première. */
const OWNER_FIRST_MS = 1500;

/**
 * Une demande diffusée à toutes les interfaces (automatisation, pastille) : celle qui fait tourner la conversation
 * réserve tout de suite, les autres attendent, pour ne pas lancer un tour à côté de celui de l’utilisateur. Au repos
 * partout, d’après le cœur, personne n’attend. Le cœur ne sait pas le dire : on attend.
 */
export async function letOwnerClaimFirst(id: string) {
  if (runsHere(id)) return;
  const idle = await invoke<boolean>("ui.idle", { conversation: id }).catch((error: unknown) => {
    console.warn("Le cœur ne sait pas si la conversation tourne ailleurs, attente :", error);
    return false;
  });
  if (idle !== true) await sleep(OWNER_FIRST_MS);
}

/** Vrai à la première réception d’une demande du cœur : elle peut arriver par l’événement et par `ui.waiting`. */
function firstTime(requestId: string) {
  if (handled.has(requestId)) return false;
  handled.add(requestId);
  return true;
}

/**
 * Réserve une demande diffusée à toutes les interfaces ouvertes, fait le travail, puis rend sa réponse ou son erreur.
 * Seule l’interface qui la réserve la traite.
 */
async function answer(requestId: string, work: () => Promise<unknown>) {
  const claimed = await invoke<boolean>("ui.claim", { requestId }).catch(() => false);
  if (!claimed) return;
  try {
    await invoke("ui.resolve", { requestId, result: await work() });
  } catch (error) {
    await invoke("ui.resolve", { requestId, error: errorMessage(error) }).catch(() => undefined);
  }
}

async function handle(request: AgentRunRequest) {
  if (!firstTime(request.requestId)) return;
  haltOf(request.conversation);
  // Une conversation existante ne se suit que là où elle tourne : la fenêtre principale et celle des agents ont
  // chacune leur copie de la conversation. Celle qui y fait tourner un tour réserve tout de suite ; les autres
  // attendent, pour ne pas lancer un tour à côté de celui de l’utilisateur.
  if (request.existing) await letOwnerClaimFirst(request.conversation);
  try {
    await answer(request.requestId, () => runAgentRequest(request));
  } finally {
    halts.delete(request.conversation);
  }
}

/** Étape « ai.oneShot » d’une automatisation (A-22) : le cœur la demande, la coquille fait l’appel unique. */
export interface OneShotRunRequest {
  requestId: string;
  automation: string;
  name: string;
  request: { instruction: string; context?: unknown; schema: Record<string, unknown> };
  /** Module secret dont une étape d’avant a tourné : l’appel unique suit sa règle (modèle secret seulement, A-24). */
  module?: string | null;
}

/**
 * Même appel unique que celui d’une page ou d’une fonction (`oneShot`) : modèle des pages, relais, journal. Chargé à
 * la première demande, pour ne rien ajouter au démarrage.
 */
async function handleOneShot(request: OneShotRunRequest) {
  if (!firstTime(request.requestId)) return;
  await answer(request.requestId, async () => {
    const { oneShot } = await import("../agent/oneShot");
    const caller = `automation:${request.automation}`;
    return oneShot(request.request, caller, request.module ?? caller);
  });
}

/** La suite d’une réunion finie (AP-147) : l’appel unique, au modèle d’Alfred. */
interface MeetingAnalysisRequest {
  requestId: string;
  module: string;
  request: OneShotRunRequest["request"];
}

async function handleMeetingAnalysis(request: MeetingAnalysisRequest) {
  if (!firstTime(request.requestId)) return;
  await answer(request.requestId, async () => {
    const { oneShot } = await import("../agent/oneShot");
    return oneShot(request.request, "meetings", request.module, true);
  });
}

/** Écoute les demandes `name` du cœur, et reprend celles faites avant l’ouverture de cette interface. */
function listen<T>(name: string, handler: (request: T) => Promise<void>) {
  onNativeEvent(name, (payload) => void handler(payload as T));
  void invoke<T[]>("ui.waiting", { name }).then(
    (waiting) => {
      for (const request of waiting ?? []) void handler(request);
    },
    () => undefined,
  );
}

let bound = false;

/** À appeler une fois au démarrage de la coquille ; reprend aussi les demandes faites avant son ouverture. */
export function bindAutomationAgents() {
  if (bound) return;
  bound = true;
  reportRunning();
  listen("automation:agent", handle);
  listen("automation:oneShot", handleOneShot);
  listen("meetings:analyze", handleMeetingAnalysis);
  onNativeEvent("automation:stop", (payload) => haltPassage((payload as { conversation: string }).conversation));
}

/** Ouvre une conversation dans la page Agent ; un travail de fond s’ouvre dans le fil de son agent (AP-48). */
export async function openConversation(id: string) {
  if (!useAgents.getState().ready) await useAgents.getState().load();
  const { headers } = useAgents.getState();
  const header = headers.find((known) => known.id === id);
  if (header && isBackgroundWork(header)) return openThread(workAgent(headers, header));
  await useAgents.getState().ensureLoaded(id);
  await useAgents.getState().open(id);
  useShell.getState().setView({ kind: "agent" });
}
