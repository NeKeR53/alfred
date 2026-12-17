/**
 * Page agent d’un module : la conversation de la page Agent, en pleine page, avec la consigne et les fonctions que le
 * module a choisies. La coquille la rend hors du cadre isolé ; le module n’y écrit pas de code.
 *
 * Chargement : le cadre de la page s’affiche tout de suite. La liste des conversations, le choix gardé, les
 * préférences et le dossier prévu (lectures locales) arrivent en arrière-plan, chacun sans attendre les autres. Les
 * harnais et leurs modèles ne sont jamais attendus. L’accord et le dossier se vérifient au premier message (`store.ts`).
 */
import { Archive, Bot, ExternalLink } from "lucide-react";
import { useEffect, useEffectEvent, useLayoutEffect, useRef, useState } from "react";
import { type Action, Alert, EmptyState, Stack } from "socle-ui";
import { messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { inTauri, invoke, pickFolder } from "../../lib/native";
import type { AgentPageDecl, ResolvedPage } from "../../lib/types";
import { setAgentPageBar } from "../../shell/agentPageBar";
import { notify } from "../../shell/notifications";
import { useShortcut } from "../../shell/shortcuts";
import { useShell } from "../../shell/store";
import { AgentChat } from "./AgentChat";
import { useArchiveConversation } from "./AgentPage";
import { ConversationList, useWorkspaceGit } from "./ConversationList";
import { type Autonomy, type Provider, useInstalledProviders } from "./harness";
import type { ConversationHeader } from "./model";
import { useModuleRule } from "./moduleModel";
import { usePageChoice } from "./pageChoices";
import { ownedBy, pageConversations, SHOWN_CONVERSATIONS, useHarnessAlert } from "./pageConversations";
import { declaredModel, type ModuleRule, pageAgentModelOf, sameModel } from "./pageModel";
import { type ModelChoice, useAgentPreferences, usePreferences } from "./panel/agentPreferences";
import { type AgentDefaults, bindAgentQuestions, useAgents } from "./store";
import { useRenameConversation } from "./useRenameConversation";

const reportLoad = (error: unknown) => {
  if (!useAgents.getState().loadError)
    notify({ title: messages().agent.conversationsNotLoaded, description: errorMessage(error), tone: "error" });
};

/** Modèle de la page agent ; une déclaration illisible du module se dit en repli (`fallback`). */
function pageChoice(
  decl: AgentPageDecl,
  defaults: AgentDefaults,
  pageModel: ModelChoice | null | undefined,
  saved: ModelChoice | null | undefined,
  rule: ModuleRule,
  installed: Provider[] | null,
) {
  let declared: ModelChoice | null = null;
  let wrong: string | undefined;
  try {
    declared = declaredModel(decl);
  } catch (error) {
    wrong = errorMessage(error);
  }
  const model = pageAgentModelOf(defaults, pageModel, saved, declared, rule, installed);
  return wrong ? { ...model, fallback: wrong } : model;
}

/** Autonomie initiale : accord à chaque action, sauf mode « espace de travail ». Jamais l’autonomie totale. */
function initialAutonomy(decl: AgentPageDecl): Autonomy {
  return decl.mode === "espace-de-travail" ? "workspace" : "strict";
}

/** Conversation affichée : celle choisie pendant la session, sinon la dernière utilisée, sinon le brouillon. */
function currentConversation(
  headers: readonly ConversationHeader[],
  reference: string,
  chosen: string | undefined,
): string | undefined {
  if (chosen && headers.some((header) => header.id === chosen && ownedBy(header, reference))) return chosen;
  return (
    pageConversations(headers, reference)[0]?.id ??
    headers.find((header) => !header.started && ownedBy(header, reference))?.id
  );
}

function useCurrent(reference: string) {
  const headers = useAgents((state) => state.headers);
  const chosen = useShell((state) => state.pageConversation[reference]);
  const id = currentConversation(headers, reference, chosen);
  const conversation = useAgents((state) => (id ? state.loaded[id] : undefined));
  return { headers, id, conversation };
}

interface Prepared {
  cwd: string;
  autonomy: Autonomy;
  problem: string | null;
}

export function ModuleAgentPage({ page, shown }: { page: ResolvedPage; shown: boolean }) {
  const t = useT();
  const { reference, title } = page;
  const decl = page.agent as AgentPageDecl;
  const spacePath = useShell((state) => state.snapshot?.path);
  const ready = useAgents((state) => state.ready);
  const loadError = useAgents((state) => state.loadError);
  const load = useAgents((state) => state.load);
  const defaults = useAgents((state) => state.defaults);
  const ensureLoaded = useAgents((state) => state.ensureLoaded);
  const create = useAgents((state) => state.create);
  const update = useAgents((state) => state.update);
  const send = useAgents((state) => state.send);
  const show = useAgents((state) => state.show);
  const showPageConversation = useShell((state) => state.showPageConversation);
  const { id, conversation } = useCurrent(reference);
  const archive = useArchiveConversation();
  const { pageModel } = usePreferences();
  const preferences = useAgentPreferences((state) => state.status);
  const saved = usePageChoice(reference);
  const installed = useInstalledProviders();
  const rule = useModuleRule(page.module);
  const git = useWorkspaceGit(shown ? conversation : undefined);
  const rename = useRenameConversation(conversation);
  const [prepared, setPrepared] = useState<Prepared | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);

  // biome-ignore lint/correctness/useExhaustiveDependencies: les conversations sont celles de l’espace ouvert.
  useEffect(() => {
    bindAgentQuestions();
    void load().catch(reportLoad);
  }, [load, spacePath]);

  // Dossier prévu et autonomie, sans accès au dossier ; relus quand la déclaration change ou à « Vérifier à nouveau ».
  const declaration = JSON.stringify(decl);
  // biome-ignore lint/correctness/useExhaustiveDependencies: `declaration` et `attempt` relancent la lecture.
  useEffect(() => {
    let active = true;
    invoke<Prepared | null>("agentPages.prepare", { reference }).then(
      (next) => {
        if (!active || !next) return;
        setPrepared(next);
        setProblem(next.problem);
      },
      (error) => active && setProblem(errorMessage(error)),
    );
    return () => {
      active = false;
    };
  }, [reference, declaration, attempt, shown]);

  // Les harnais installés passent au calcul : le choix change quand un harnais répond.
  const choice = pageChoice(decl, defaults, pageModel, saved, rule, installed);

  /** L’utilisateur choisit le dossier dans le sélecteur du système : c’est son accord, sous le nom qu’attend la page. */
  const grantFolder = async () => {
    const path = await pickFolder(t.agent.modulePage.folderOf(title));
    if (!path || !decl.folder) return;
    const subject = { kind: "page", module: page.module, reference: page.template ?? reference };
    try {
      await invoke("frame.folders.grantPicked", {
        subject,
        path,
        label: decl.folder.id,
      });
      setAttempt((count) => count + 1);
    } catch (error) {
      notify({ title: t.agent.modulePage.folderNotGranted, description: errorMessage(error), tone: "error" });
    }
  };

  const newDraft = () => {
    const existing = useAgents.getState().headers.find((header) => !header.started && ownedBy(header, reference));
    const draft =
      existing ??
      create({
        provider: choice.provider,
        model: choice.model,
        effort: choice.effort,
        cwd: prepared?.cwd ?? "",
        autonomy: initialAutonomy(decl),
        origin: { reference, title, agent: true, cwd: prepared?.cwd ?? "" },
      });
    showPageConversation(reference, draft.id);
  };

  // Une conversation est toujours ouverte ; la dernière est reprise à l’ouverture de la page.
  // biome-ignore lint/correctness/useExhaustiveDependencies: `newDraft` change à chaque rendu.
  useEffect(() => {
    if (!ready || loadError) return;
    if (!id) newDraft();
    else {
      showPageConversation(reference, id);
      void ensureLoaded(id);
    }
  }, [ready, loadError, id, reference, ensureLoaded, showPageConversation]);

  const unread = conversation?.unread;
  useEffect(() => {
    if (shown && id && unread) update(id, { unread: false });
  }, [shown, id, unread, update]);

  // Le brouillon suit ce qui arrive en arrière-plan (choix gardé, harnais trouvés, dossier), tant que rien n’est parti.
  const draft = conversation && !conversation.started ? conversation : undefined;
  const applied = useRef("");
  useEffect(() => {
    if (!draft?.origin) return;
    // Une fois par brouillon et par choix : deux fenêtres qui montrent la page ne se reprennent pas le modèle.
    const wanted = JSON.stringify([draft.id, choice.provider, choice.model, choice.effort]);
    if (applied.current !== wanted && !sameModel(draft, choice))
      update(draft.id, { provider: choice.provider, model: choice.model, effort: choice.effort });
    applied.current = wanted;
    const planned = !draft.cwd || draft.cwd === draft.origin.cwd;
    if (prepared?.cwd && planned && draft.origin.cwd !== prepared.cwd)
      update(draft.id, { cwd: prepared.cwd, origin: { ...draft.origin, cwd: prepared.cwd } });
  }, [draft, choice, prepared, update]);

  useShortcut("renameConversation", shown && conversation?.started ? () => void rename() : undefined);

  // Le nom et les actions vont dans la barre du haut. La barre ne change qu’avec ce qu’elle montre ; un clic exécute
  // toujours la version courante des actions.
  const newDraftNow = useEffectEvent(() => newDraft());
  const renameNow = useEffectEvent(() => rename());
  const conversationId = conversation?.id;
  const conversationTitle = conversation?.title;
  const started = Boolean(conversation?.started);
  const canStart = ready && !draft;
  // biome-ignore lint/correctness/useExhaustiveDependencies: `archive` et `show` ne changent pas ce que la barre montre.
  useLayoutEffect(() => {
    if (!shown) return;
    const actions: Action[] = [
      {
        id: "new",
        label: t.agent.newConversation,
        icon: <Bot size={16} />,
        isDisabled: !canStart,
        onPress: () => newDraftNow(),
      },
      {
        id: "open",
        label: t.agent.openInAgentPage,
        icon: <ExternalLink size={15} />,
        isHidden: !started,
        onPress: () => conversationId && void show(conversationId),
      },
      {
        id: "archive",
        label: t.agent.archiveNamed(conversationTitle ?? ""),
        icon: <Archive size={16} />,
        isHidden: !started,
        onPress: () => conversationId && archive(conversationId, conversationTitle ?? ""),
      },
      {
        id: "rename",
        label: t.agent.renameConversation,
        shortcut: "F2",
        isHidden: !started,
        onPress: () => void renameNow(),
      },
    ];
    return setAgentPageBar(reference, { title: conversationTitle, actions });
  }, [shown, reference, conversationId, conversationTitle, started, canStart, t]);

  const harnessAlert = useHarnessAlert(conversation, choice);
  const asking = useRef(false);
  const ask = (text: string) => {
    if (!draft || asking.current) return;
    asking.current = true;
    void send(draft.id, { text, attachments: [], contexts: [] })
      .catch((error) => notify({ title: t.agent.transcript.notSent, description: errorMessage(error), tone: "error" }))
      .finally(() => {
        asking.current = false;
      });
  };

  return (
    <Stack as="section" aria-label={title} direction="row" align="stretch" fill>
      <AgentChat
        conversation={conversation}
        title={title}
        header={false}
        git={git}
        loading={!ready || (Boolean(id) && !conversation)}
        loadError={Boolean(loadError)}
        onRetryLoad={() => void load().catch(reportLoad)}
        shown={shown}
        placeholder={t.agent.modulePage.placeholder}
        alerts={
          problem ? (
            <Alert
              tone="warning"
              action={
                inTauri && prepared?.problem && decl.folder
                  ? { label: t.agent.modulePage.chooseFolder, onPress: () => void grantFolder() }
                  : { label: t.agent.modulePage.checkAgain, onPress: () => setAttempt((count) => count + 1) }
              }
            >
              {problem}
            </Alert>
          ) : harnessAlert ? (
            harnessAlert
          ) : draft && choice.fallback && preferences !== "loading" ? (
            <Alert>{t.agent.modulePage.fallback(choice.fallback)}</Alert>
          ) : undefined
        }
        empty={
          <EmptyState
            title={title}
            description={page.description || t.agent.modulePage.askQuestion}
            suggestions={decl.suggestions?.map((text, index) => ({
              id: String(index),
              label: text,
              onPress: () => ask(text),
            }))}
          />
        }
      />
    </Stack>
  );
}

/** Panneau de droite d’une page agent : ses conversations précédentes, puis les détails de celle qui est ouverte. */
export function ModuleAgentDetail({ page }: { page: ResolvedPage }) {
  const t = useT();
  const { headers, id, conversation } = useCurrent(page.reference);
  const showPageConversation = useShell((state) => state.showPageConversation);
  const archive = useArchiveConversation();
  const git = useWorkspaceGit(conversation);
  const mine = pageConversations(headers, page.reference);
  const [limit, setLimit] = useState(SHOWN_CONVERSATIONS);
  const shown = mine.filter((header, index) => index < limit || header.id === id);
  return (
    <ConversationList
      conversations={shown}
      known={headers}
      activeId={id ?? null}
      active={conversation}
      git={git}
      title={
        mine.length > shown.length
          ? t.agent.modulePage.lastConversations(shown.length, mine.length)
          : t.agent.modulePage.pageConversations
      }
      onShowMore={mine.length > shown.length ? () => setLimit(limit + SHOWN_CONVERSATIONS) : undefined}
      orderKey="agent-page"
      onOpen={(next) => showPageConversation(page.reference, next)}
      onArchive={(header) => archive(header.id, header.title)}
    />
  );
}
