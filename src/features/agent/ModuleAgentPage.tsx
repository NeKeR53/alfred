/**
 * Page agent d’un module : la conversation de la page Agent, en pleine page, avec la consigne et les fonctions que le
 * module a choisies. La coquille la rend hors du cadre isolé ; le module n’y écrit pas de code.
 *
 * Chargement : le cadre de la page s’affiche tout de suite. La liste des conversations, le choix gardé, les
 * préférences et le dossier prévu (lectures locales) arrivent en arrière-plan, chacun sans attendre les autres. Les
 * harnais et leurs modèles ne sont jamais attendus. L’accord et le dossier se vérifient au premier message (`store.ts`).
 */
import { Archive, Bot, ExternalLink } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { type Action, Alert, EmptyState } from "socle-ui";
import { inTauri, invoke, pickFolder } from "../../lib/native";
import type { AgentPageDecl, ResolvedPage } from "../../lib/types";
import { notify } from "../../shell/notifications";
import { useShortcut } from "../../shell/shortcuts";
import { useShell } from "../../shell/store";
import { AgentChat } from "./AgentChat";
import { useArchiveConversation } from "./AgentPage";
import { ConversationList, useWorkspaceGit } from "./ConversationList";
import { type Autonomy, PROVIDER_LABEL, useInstalledProviders } from "./harness";
import type { ConversationHeader } from "./model";
import { usePageChoice } from "./pageChoices";
import { agentModel, declaredModel, pageAgentModelOf, sameModel } from "./pageModel";
import { type ModelChoice, useAgentPreferences, usePreferences } from "./panel/agentPreferences";
import { bindAgentQuestions, useAgents } from "./store";

const errorText = (error: unknown) => (error instanceof Error ? error.message : String(error));
const reportLoad = (error: unknown) => {
  if (!useAgents.getState().loadError)
    notify({ title: "Conversations non chargées", description: errorText(error), tone: "error" });
};

/** Autonomie initiale : accord à chaque action, sauf mode « espace de travail ». Jamais l’autonomie totale. */
export function initialAutonomy(decl: AgentPageDecl): Autonomy {
  return decl.mode === "espace-de-travail" ? "workspace" : "strict";
}

const ownedBy = (header: ConversationHeader, reference: string) =>
  Boolean(header.origin?.agent) && header.origin?.reference === reference && !header.archived;

/** Conversations commencées de la page, la plus récemment utilisée d’abord. */
export function pageConversations(headers: readonly ConversationHeader[], reference: string): ConversationHeader[] {
  return headers
    .filter((header) => header.started && ownedBy(header, reference))
    .sort((left, right) => right.updatedAt - left.updatedAt);
}

/** Conversation affichée : celle choisie pendant la session, sinon la dernière utilisée, sinon le brouillon. */
export function currentConversation(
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
  const id = useMemo(() => currentConversation(headers, reference, chosen), [headers, reference, chosen]);
  const conversation = useAgents((state) => (id ? state.loaded[id] : undefined));
  return { headers, id, conversation };
}

/** Conversations montrées dans le panneau : au-delà, la liste ralentit ; les plus anciennes sont dans la page Agent. */
export const SHOWN_CONVERSATIONS = 100;

interface Prepared {
  cwd: string;
  autonomy: Autonomy;
  problem: string | null;
}

export function ModuleAgentPage({ page, shown }: { page: ResolvedPage; shown: boolean }) {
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
  const git = useWorkspaceGit(shown ? conversation : undefined);
  const [renaming, setRenaming] = useState(false);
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
      (error) => active && setProblem(errorText(error)),
    );
    return () => {
      active = false;
    };
  }, [reference, declaration, attempt, shown]);

  // biome-ignore lint/correctness/useExhaustiveDependencies: `installed` recalcule le choix quand un harnais répond.
  const choice = useMemo(() => {
    let declared: ModelChoice | null = null;
    let wrong: string | undefined;
    try {
      declared = declaredModel(decl);
    } catch (error) {
      wrong = errorText(error);
    }
    const model = pageAgentModelOf(defaults, pageModel, saved, declared);
    return wrong ? { ...model, fallback: wrong } : model;
  }, [defaults, pageModel, saved, decl, installed]);

  /** L’utilisateur choisit le dossier dans le sélecteur du système : c’est son accord, sous le nom qu’attend la page. */
  const grantFolder = async () => {
    const path = await pickFolder(`Dossier de « ${title} »`);
    if (!path || !decl.folder) return;
    try {
      await invoke("frame.folders.grantPicked", {
        subject: { kind: "page", module: page.module, reference: page.template ?? reference },
        path,
        label: decl.folder.id,
      });
      setAttempt((count) => count + 1);
    } catch (error) {
      notify({ title: "Dossier non accordé", description: errorText(error), tone: "error" });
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
  useEffect(() => {
    if (!draft?.origin) return;
    if (!sameModel(draft, choice))
      update(draft.id, { provider: choice.provider, model: choice.model, effort: choice.effort });
    const planned = !draft.cwd || draft.cwd === draft.origin.cwd;
    if (prepared?.cwd && planned && draft.origin.cwd !== prepared.cwd)
      update(draft.id, { cwd: prepared.cwd, origin: { ...draft.origin, cwd: prepared.cwd } });
  }, [draft, choice, prepared, update]);

  useShortcut("renameConversation", shown && conversation?.started && !renaming ? () => setRenaming(true) : undefined);

  const actions: Action[] = [
    {
      id: "new",
      label: "Nouvelle conversation",
      icon: <Bot size={16} />,
      isDisabled: !ready || Boolean(draft),
      onPress: newDraft,
    },
    {
      id: "open",
      label: "Ouvrir dans la page Agent",
      icon: <ExternalLink size={15} />,
      isHidden: !conversation?.started,
      onPress: () => conversation && void show(conversation.id),
    },
    {
      id: "archive",
      label: `Archiver ${conversation?.title ?? ""}`,
      icon: <Archive size={16} />,
      isHidden: !conversation?.started,
      onPress: () => conversation && archive(conversation.id, conversation.title),
    },
    {
      id: "rename",
      label: "Renommer",
      shortcut: "F2",
      isHidden: !conversation?.started,
      onPress: () => setRenaming(true),
    },
  ];

  // Conversation reprise dont le harnais a disparu : elle garde son historique, l’utilisateur choisit de continuer.
  const missing =
    conversation?.started && installed?.length && !installed.includes(conversation.provider) ? conversation : undefined;
  const replacement = missing ? (installed?.includes(choice.provider) ? choice : agentModel(defaults)) : undefined;
  const asking = useRef(false);
  const ask = (text: string) => {
    if (!draft || asking.current) return;
    asking.current = true;
    void send(draft.id, { text, attachments: [], contexts: [] })
      .catch((error) => notify({ title: "Message non envoyé", description: errorText(error), tone: "error" }))
      .finally(() => {
        asking.current = false;
      });
  };

  return (
    <section className="agents-page" aria-label={title}>
      <div className="agents-page__lead">
        <AgentChat
          conversation={conversation}
          title={title}
          actions={actions}
          git={git}
          loading={!ready || (Boolean(id) && !conversation)}
          loadError={Boolean(loadError)}
          onRetryLoad={() => void load().catch(reportLoad)}
          renaming={renaming}
          onRenamingChange={setRenaming}
          shown={shown}
          placeholder="Posez votre question…"
          alerts={
            problem ? (
              <Alert
                tone="warning"
                action={
                  inTauri && prepared?.problem && decl.folder
                    ? { label: "Choisir le dossier", onPress: () => void grantFolder() }
                    : { label: "Vérifier à nouveau", onPress: () => setAttempt((count) => count + 1) }
                }
              >
                {problem}
              </Alert>
            ) : missing && replacement ? (
              <Alert
                tone="warning"
                action={{
                  label: `Continuer avec ${PROVIDER_LABEL[replacement.provider]}`,
                  onPress: () =>
                    update(missing.id, {
                      provider: replacement.provider,
                      model: replacement.model,
                      effort: replacement.effort,
                    }),
                }}
              >
                {`${PROVIDER_LABEL[missing.provider]}, utilisé par cette conversation, n’est plus installé.`}
              </Alert>
            ) : draft && choice.fallback && preferences !== "loading" ? (
              <Alert>{`${choice.fallback}. Vous pouvez choisir un autre modèle sous la saisie.`}</Alert>
            ) : undefined
          }
          empty={
            <EmptyState
              title={title}
              description={page.description || "Posez votre question."}
              suggestions={decl.suggestions?.map((text, index) => ({
                id: String(index),
                label: text,
                onPress: () => ask(text),
              }))}
            />
          }
        />
      </div>
    </section>
  );
}

/** Panneau de droite d’une page agent : ses conversations précédentes, puis les détails de celle qui est ouverte. */
export function ModuleAgentDetail({ page }: { page: ResolvedPage }) {
  const { headers, id, conversation } = useCurrent(page.reference);
  const showPageConversation = useShell((state) => state.showPageConversation);
  const archive = useArchiveConversation();
  const git = useWorkspaceGit(conversation);
  const mine = useMemo(() => pageConversations(headers, page.reference), [headers, page.reference]);
  const shown = useMemo(
    () => mine.filter((header, index) => index < SHOWN_CONVERSATIONS || header.id === id),
    [mine, id],
  );
  return (
    <ConversationList
      conversations={shown}
      known={headers}
      activeId={id ?? null}
      active={conversation}
      git={git}
      title={
        mine.length > shown.length
          ? `${SHOWN_CONVERSATIONS} dernières conversations sur ${mine.length}`
          : "Conversations de la page"
      }
      orderKey="agent-page"
      onOpen={(next) => showPageConversation(page.reference, next)}
      onArchive={(header) => archive(header.id, header.title)}
    />
  );
}
