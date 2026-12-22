import { BookMarked, File, Folder, FolderOpen, Terminal } from "lucide-react";
import { type ReactNode, startTransition, useEffect, useEffectEvent, useRef, useState } from "react";
import { flushSync } from "react-dom";
import {
  Alert,
  AttachmentChip,
  AttachmentList,
  ChatComposer,
  type ChatComposerHandle,
  ChatOptionButton,
  ChatOptions,
  Link,
  type MentionReference,
  type MentionTrigger,
} from "socle-ui";
import { ALFRED_LOCALES, alfredMessages, messages, useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { withFinally } from "../../lib/finally";
import { inTauri, pickFolder } from "../../lib/native";
import { useRetain } from "../../shell/domainStore";
import { dropIsWithin, pageTakesDrop } from "../../shell/fileDrop";
import { notify } from "../../shell/notifications";
import { isCreator, useShell } from "../../shell/store";
import { ALFRED_AGENT, knownAgents, rosterStore, workingAgents } from "../roster/store";
import { openSettings } from "../settings/open";
import { DictationButton } from "../voice/DictationButton";
import { spokenContext } from "../voice/spokenRequest";
import { useVoice } from "../voice/store";
import { blankDraft, type ComposerDraft, hasDraft, useComposerDrafts } from "./drafts";
import {
  attachmentsFromPaths,
  isImage,
  MAX_ATTACHMENTS,
  type PreparedAttachment,
  prepareAttachments,
  saveBlobs,
} from "./files";
import type { Autonomy } from "./harness";
import {
  type ComposerReference,
  type ComposerReferenceMention,
  loadComposerReferences,
  REFERENCE_TRIGGER,
  type ReferenceKind,
  referenceDisplayName,
  trimComposerReferences,
} from "./lib/composerReferences";
import type { Conversation, UserMessage } from "./model";
import { applyModuleAgent } from "./moduleAgent";
import { rememberPageChoice } from "./pageChoices";
import { AgentChoice } from "./panel/AgentChoice";
import { ChoicePicker } from "./panel/ChoicePicker";
import { QueueList } from "./QueueList";
import { useAgents } from "./store";
import { QUOTE_EVENT } from "./Transcript";
import { noteUserWords } from "./userWords";
import { WatchLines } from "./watches";

const AUTONOMIES: Autonomy[] = ["ask", "auto", "strict", "workspace"];

/** Actions du store des brouillons (stables), lues hors du composant : React Compiler y refuse `useComposerDrafts.getState()`. */
const draftActions = () => useComposerDrafts.getState();

/** Vue Tauri de la fenêtre, chargée à la demande : React Compiler 1.0 refuse `import()` dans un composant. */
async function currentWebview() {
  const { getCurrentWebview } = await import("@tauri-apps/api/webview");
  return getCurrentWebview();
}

function failure(title: string, error: unknown) {
  notify({ title, description: errorMessage(error), tone: "error" });
}

/**
 * Ligne sous la saisie, hors du cadre comme dans OneApp : à gauche l’état (résumé Git) et le rappel des raccourcis
 * pendant une réponse ; à droite le modèle et le raisonnement (modifiables pendant la réponse, comme dans OneApp, pour
 * le message suivant), l’autonomie, puis le dossier de travail.
 */
function ConversationOptions({
  conversation,
  locked,
  responding,
  status,
}: {
  conversation: Conversation;
  locked: boolean;
  responding: boolean;
  status?: ReactNode;
}) {
  const t = useT();
  const c = t.agent.composer;
  const update = useAgents((state) => state.update);
  const spaceDir = useShell((state) => state.snapshot?.path ?? "");
  // La puce « Module » n’existe que si un module a une vue de conversation : sans elle, rien de plus n’est monté.
  const withViews = useShell((state) => Boolean(state.snapshot?.conversationViews?.length));
  const started = conversation.turns.length > 0;
  // Page agent dont le dossier n’est pas encore connu : il se vérifie au premier message.
  const folder = !conversation.cwd
    ? c.pageFolder
    : conversation.cwd === spaceDir
      ? c.spaceFolder
      : (conversation.cwd.split(/[\\/]/).pop() ?? conversation.cwd);
  return (
    <ChatOptions label={c.settings} start={status}>
      {/* Le fil d’un agent (AP-15) appartient à cet agent : pas de choix. */}
      {conversation.origin || conversation.thread ? null : (
        <RosterChoice conversation={conversation} disabled={locked || responding || started} />
      )}
      {conversation.origin || !(withViews || conversation.module) ? null : (
        <ModuleChoice conversation={conversation} disabled={locked || responding || started} />
      )}
      <AgentChoice
        value={{ provider: conversation.provider, model: conversation.model, effort: conversation.effort }}
        launched={conversation.launched}
        cwd={conversation.cwd || spaceDir}
        disabled={locked}
        onChooseShown={() => openSettings("agents")}
        onChange={(choice) => {
          // Page agent d’un module : ce choix vaut aussi pour ses conversations suivantes.
          if (conversation.origin?.agent) rememberPageChoice(conversation.origin.reference, choice);
          update(conversation.id, {
            provider: choice.provider,
            model: choice.model,
            effort: choice.effort,
            // Comme dans OneApp : un autre harnais ne peut pas reprendre la session ; la suivante rejoue l’historique.
            ...(choice.provider !== conversation.provider ? { sessionId: undefined } : {}),
          });
        }}
      />
      <ChoicePicker
        name={c.autonomyName}
        value={conversation.autonomy}
        choices={AUTONOMIES.map((value) => ({ value, label: c.autonomies[value] }))}
        placeholder={c.autonomy}
        disabled={locked || responding}
        align="end"
        onChange={(value) => update(conversation.id, { autonomy: value as Autonomy })}
      />
      <ChatOptionButton
        icon={<FolderOpen size={13} />}
        label={folder}
        aria-label={c.folderLabel(folder, conversation.cwd)}
        isDisabled={locked || responding || !inTauri || started}
        onPress={async () => {
          const selected = await pickFolder(c.pickFolder);
          if (selected) update(conversation.id, { cwd: selected });
        }}
      />
    </ChatOptions>
  );
}

/**
 * Agent de la conversation (AP-6), avant le premier message : Alfred, Builder (profil créateur) ou un agent validé de
 * l’espace. Fixé une fois la conversation lancée. Choisir un agent reprend son harnais et son modèle s’il en a ; le
 * mode reste celui d’Alfred (AP-68). Sans autre agent que Alfred, la puce n’existe pas.
 */
function RosterChoice({ conversation, disabled }: { conversation: Conversation; disabled: boolean }) {
  const t = useT();
  const update = useAgents((state) => state.update);
  const creator = useShell((state) => isCreator(state));
  // Lu une fois l’espace connu : la liste appartient à l’espace, une lecture d’avant serait aussitôt refaite.
  const spaceKnown = useShell((state) => Boolean(state.snapshot?.path));
  useRetain(spaceKnown ? rosterStore : undefined);
  const roster = rosterStore.useStore((state) => state.data);
  const working = workingAgents(knownAgents(roster), creator);
  const current = conversation.agent ?? ALFRED_AGENT;
  // Sans fiche de l’espace, pas de choix à côté de la saisie (le démarrage ne monte rien de plus) : Builder s’ouvre par
  // la palette (« Nouvelle conversation avec Builder ») ou par sa section du menu.
  if (!working.some((agent) => !agent.builtIn) && current === ALFRED_AGENT) return null;
  const choices = working.map((agent) => ({ value: agent.id, label: agent.name }));
  return (
    <ChoicePicker
      name={t.roster.agent}
      value={current}
      choices={choices}
      placeholder={working.find((agent) => agent.id === current)?.name ?? current}
      disabled={disabled}
      onChange={(value) => {
        const agent = working.find((known) => known.id === value);
        update(conversation.id, {
          agent: value === ALFRED_AGENT ? undefined : value,
          ...(agent?.provider
            ? { provider: agent.provider, model: agent.model ?? undefined, effort: agent.effort ?? undefined }
            : {}),
        });
      }}
    />
  );
}

/**
 * Module de la conversation Alfred, avant le premier message : l’agent travaille alors avec ses skills, ses fonctions
 * et ses vues (`Conversation.module`). Fixé une fois la conversation lancée. Seuls les modules qui ont une vue de
 * conversation sont proposés.
 */
function ModuleChoice({ conversation, disabled }: { conversation: Conversation; disabled: boolean }) {
  const t = useT();
  const update = useAgents((state) => state.update);
  const modules = useShell((state) => state.snapshot?.modules);
  const views = useShell((state) => state.snapshot?.conversationViews);
  const choices = [
    { value: "", label: t.agent.views.noModule },
    ...(modules ?? [])
      .filter(
        (module) =>
          module.id === conversation.module ||
          (!module.hidden && (views ?? []).some((view) => view.module === module.id)),
      )
      .map((module) => ({ value: module.id, label: module.name || module.id })),
  ];
  if (!conversation.module && choices.length < 2) return null;
  return (
    <ChoicePicker
      name={t.agent.views.module}
      value={conversation.module ?? ""}
      choices={choices}
      placeholder={conversation.module ?? t.agent.views.noModule}
      disabled={disabled}
      onChange={(value) => {
        update(conversation.id, { module: value || undefined });
        if (value)
          applyModuleAgent(conversation.id, value).catch((error) =>
            notify({
              title: messages().modules.moduleAgent.notApplied,
              description: errorMessage(error),
              tone: "error",
            }),
          );
      }}
    />
  );
}

/** Les collages se numérotent dans l’ordre, comme les cartes « Texte collé N » de OneApp : en retirer un renumérote les suivants. */
export function numberPastes(pastes: ComposerDraft["pastes"]): ComposerDraft["pastes"] {
  let index = 0;
  return pastes.map((paste) => (isPasteTitle(paste.title) ? { ...paste, title: pasteTitle(++index) } : paste));
}

/** Titre d’un collage numéroté, dans la langue en cours. */
const pasteTitle = (index: number) => `${messages().agent.composer.pasted} ${index}`;

/** Collage numéroté, quelle que soit la langue où il a été nommé. */
const isPasteTitle = (title: string) =>
  ALFRED_LOCALES.some((locale) => title.startsWith(alfredMessages(locale.id).agent.composer.pasted));

function isMention(reference: ComposerReference): reference is ComposerReferenceMention {
  const { id, offset } = reference as Partial<ComposerReferenceMention>;
  return typeof id === "string" && Number.isInteger(offset);
}

/**
 * Remet un message dans la saisie d’une autre conversation, même pas encore affichée : « Repartir d’ici » depuis un
 * message de l’utilisateur, comme dans OneApp, ouvre la reprise avec ce message prêt à être corrigé et renvoyé.
 */
export async function restoreMessageDraft(conversation: string, message: UserMessage): Promise<void> {
  const drafts = useComposerDrafts.getState();
  if (!drafts.ready) await drafts.load();
  useComposerDrafts.getState().update(conversation, (current) => mergeIntoDraft(message, current));
}

/**
 * Remet un message (de la file, ou dont l’envoi a échoué) dans la saisie : seul s’il n’y a rien d’autre, sinon
 * devant ce qui est déjà écrit, ses pastilles à leur place et celles du brouillon décalées d’autant.
 */
export function mergeIntoDraft(message: UserMessage | ComposerDraft, current: ComposerDraft): ComposerDraft {
  const pastes = "pastes" in message ? message.pastes : message.contexts;
  const references = (message.references ?? []).filter(isMention);
  if (!hasDraft(current))
    return { text: message.text, references, attachments: message.attachments.slice(0, MAX_ATTACHMENTS), pastes };
  const separator = message.text && current.text.trim() ? "\n\n" : "";
  const shift = message.text.length + separator.length;
  return {
    text: `${message.text}${separator}${current.text}`,
    references: [...references, ...current.references.map((item) => ({ ...item, offset: item.offset + shift }))],
    attachments: [
      ...message.attachments,
      ...current.attachments.filter((item) => !message.attachments.some((known) => known.path === item.path)),
    ].slice(0, MAX_ATTACHMENTS),
    pastes: numberPastes([...pastes, ...current.pastes]),
  };
}

/** Déclencheurs de la saisie : `/` commandes et skills, `$` skills, `@` fichiers du dossier de travail. */
const TRIGGERS: { char: string; kind: ReferenceKind }[] = [
  { char: "/", kind: "command" },
  { char: "$", kind: "skill" },
  { char: "@", kind: "file" },
];

const referenceId = (reference: ComposerReference) => `${reference.kind}:${reference.path}`;

function referenceIcon(item: ComposerReference) {
  if (item.kind === "skill") return <BookMarked size={14} aria-hidden="true" />;
  if (item.kind === "command") return <Terminal size={14} aria-hidden="true" />;
  return item.name.endsWith("/") ? <Folder size={14} aria-hidden="true" /> : <File size={14} aria-hidden="true" />;
}

/** Détail à droite de la suggestion, comme dans OneApp : le dossier du fichier, sinon « Skill » ou « Commande ». */
function referenceDetail(item: ComposerReference) {
  if (item.kind === "file") return item.name.replace(/\/$/, "").split(/[\\/]/).slice(0, -1).join("/") || ".";
  return item.kind === "skill" ? messages().agent.composer.skill : messages().agent.composer.command;
}

/** Pastille de `MentionInput` d’une référence du brouillon ; la clé de la pastille est l’identifiant de la référence. */
function toMention(reference: ComposerReferenceMention): MentionReference {
  return {
    key: reference.id,
    trigger: REFERENCE_TRIGGER[reference.kind],
    id: referenceId(reference),
    label: referenceDisplayName(reference),
    offset: reference.offset,
  };
}

/** Les pastilles de la saisie sont celles du brouillon : mêmes clés, mêmes places. */
function samePlaces(references: readonly ComposerReferenceMention[], mentions: readonly MentionReference[]): boolean {
  return (
    references.length === mentions.length &&
    references.every(
      (reference, index) => reference.id === mentions[index].key && reference.offset === mentions[index].offset,
    )
  );
}

/**
 * Saisie d’un message : `ChatComposer` et `ChatOptions` de Socle (D-371 à D-374). Texte et pastilles de références
 * (`/`, `$`, `@`), fichiers joints (menu « + », dépôt, collage d’image), collages longs en « Texte collé N »,
 * brouillon gardé par conversation. Entrée envoie, Maj+Entrée va à la ligne ; pendant une réponse, ⌘/Ctrl+Entrée met
 * en file et Échap arrête l’agent.
 */
export function Composer({
  conversation,
  responding,
  stopRunning,
  compact = false,
  status,
  placeholder,
  onDraggingChange,
  quiet = false,
  dropWithin,
}: {
  conversation: Conversation;
  responding: boolean;
  /** L’agent ne répond pas, mais un travail tourne sous son fil : « Arrêter » l’arrête (AP-81). */
  stopRunning?: () => Promise<unknown>;
  /** Panneau de droite : la saisie seule, sans les réglages de la conversation. */
  compact?: boolean;
  /**
   * État affiché à gauche, sur la ligne du choix du modèle (résumé des fichiers modifiés), comme dans OneApp ; masqué
   * pendant une réponse et tant qu’un message attend dans la file.
   */
  status?: ReactNode;
  /** Invite d’une conversation encore vide. */
  placeholder?: string;
  /** Saisie placée dans une page : elle ne prend pas le focus quand elle s’affiche. */
  quiet?: boolean;
  /** Zone qui reçoit les fichiers déposés ; absente, toute la fenêtre. */
  dropWithin?: () => HTMLElement | null;
  /** Fichiers survolés : la page couvre sa zone de dépôt, comme celle de OneApp. */
  onDraggingChange?: (dragging: boolean) => void;
}) {
  const t = useT();
  const c = t.agent.composer;
  const send = useAgents((state) => state.send);
  const stop = useAgents((state) => state.stop);
  const unqueue = useAgents((state) => state.unqueue);
  const sendQueuedNow = useAgents((state) => state.sendQueuedNow);
  const retry = useAgents((state) => state.retry);
  const reorderQueued = useAgents((state) => state.reorderQueued);
  const editQueued = useAgents((state) => state.editQueued);
  const agentsReady = useAgents((state) => state.ready);
  const lastStatus = useAgents((state) => state.loaded[conversation.id]?.turns.at(-1)?.status);
  const queued = useAgents((state) => state.runtime[conversation.id]?.queued) ?? [];
  // Le résumé des fichiers modifiés est un état de fin : il attend que l’agent ait fini et que la file soit vide, pour
  // que rien ne marque une fin entre deux messages qui s’enchaînent.
  const shownStatus = responding || lastStatus === "running" || queued.length ? undefined : status;
  const conversationId = conversation.id;
  const spaceDir = useShell((state) => state.snapshot?.path ?? "");
  const cwd = conversation.cwd || spaceDir;
  const draft = useComposerDrafts((state) => state.drafts[conversationId] ?? blankDraft);
  const draftsReady = useComposerDrafts((state) => state.ready);
  const draftsLoadError = useComposerDrafts((state) => state.loadError);
  const draftUnreadable = useComposerDrafts((state) => state.unreadable.includes(conversationId));
  const { update, patch, clear, read, retry: retryDrafts, discardUnreadable } = draftActions();
  // Comme OneApp : rien ne se saisit tant que les conversations et les brouillons ne sont pas prêts.
  const locked = !agentsReady || !draftsReady || draftUnreadable;
  // Le dépôt prévient toujours le dernier `onDraggingChange` reçu, sans rebrancher l’écoute.
  const setDragging = useEffectEvent((next: boolean) => onDraggingChange?.(next));
  const [pendingAttachments, setPendingAttachments] = useState(0);
  const attaching = pendingAttachments > 0;
  const dictation = useVoice((state) => state.dictation);
  const partial = useVoice((state) => state.partial);
  const composer = useRef<ChatComposerHandle>(null);
  /** Verrou immédiat : plusieurs Entrée avant le rendu suivant n’envoient qu’un message. */
  const sending = useRef(false);
  /**
   * Saisie déjà partie (l’objet `live` envoyé) : jusqu’à la frappe suivante, ou un brouillon changé ailleurs, elle
   * n’est pas renvoyée. Chacun des deux remplace `live`.
   */
  const sent = useRef<{ text: string; mentions: MentionReference[] } | null>(null);
  const previewed = useRef(new Set<string>());
  /** Références proposées par les suggestions, par identifiant de pastille : la pastille choisie retrouve son chemin. */
  const catalog = useRef(new Map<string, ComposerReference>());

  useEffect(() => {
    void useComposerDrafts.getState().load();
  }, []);

  // Pendant qu’un agent écrit, la page se redessine plusieurs fois par seconde : le texte et les pastilles tapés
  // vivent donc ici, appliqués tout de suite (`flushSync`), et le brouillon partagé suit en transition.
  const [live, setLive] = useState(() => ({ text: draft.text, mentions: draft.references.map(toMention) }));
  const [seen, setSeen] = useState(draft);
  if (draft !== seen) {
    setSeen(draft);
    if (draft.text !== live.text || !samePlaces(draft.references, live.mentions)) {
      setLive({ text: draft.text, mentions: draft.references.map(toMention) });
    }
  }
  /** Références du brouillon pour les pastilles de la saisie : celles déjà connues gardent leur chemin. */
  const fromMentions = (mentions: readonly MentionReference[]): ComposerReferenceMention[] => {
    const known = new Map(read(conversationId).references.map((reference) => [reference.id, reference]));
    return mentions.flatMap((mention) => {
      const reference = known.get(mention.key) ?? catalog.current.get(mention.id);
      return reference
        ? [
            {
              name: reference.name,
              path: reference.path,
              kind: reference.kind,
              ...(reference.description ? { description: reference.description } : {}),
              id: mention.key,
              offset: mention.offset,
            },
          ]
        : [];
    });
  };
  const type = (text: string, mentions: MentionReference[]) => {
    flushSync(() => setLive({ text, mentions }));
    const references = fromMentions(mentions);
    startTransition(() => patch(conversationId, { text, references }));
  };

  // biome-ignore lint/correctness/useExhaustiveDependencies: focus voulu au changement de conversation.
  useEffect(() => {
    if (!quiet) composer.current?.focus();
  }, [conversationId]);

  // Une image jointe sans vignette (brouillon relu, capture déposée) reçoit la sienne.
  useEffect(() => {
    const missing = draft.attachments.filter(
      (item) => !item.preview && isImage(item.path) && !previewed.current.has(item.path),
    );
    if (!missing.length) return;
    for (const item of missing) previewed.current.add(item.path);
    void prepareAttachments(missing).then((prepared) => {
      const previews = new Map(prepared.flatMap((item) => (item.preview ? [[item.path, item.preview]] : [])));
      if (!previews.size) return;
      update(conversationId, (current) => ({
        ...current,
        attachments: current.attachments.map((item) =>
          previews.has(item.path) ? { ...item, preview: previews.get(item.path) } : item,
        ),
      }));
    });
  }, [draft.attachments, conversationId, update]);

  // « Citer dans la réponse » ajoute le passage en citation Markdown à la fin de la saisie, puis lui rend le focus.
  useEffect(() => {
    const quote = (event: Event) => {
      const { conversationId: target, text: quoted } = (event as CustomEvent<{ conversationId: string; text: string }>)
        .detail;
      if (target !== conversationId) return;
      const block = `${quoted
        .trim()
        .split("\n")
        .map((line) => `> ${line}`)
        .join("\n")}\n\n`;
      update(conversationId, (current) => {
        const before = current.text.replace(/\s*$/, "");
        return { ...current, text: before ? `${before}\n\n${block}` : block };
      });
      requestAnimationFrame(() => composer.current?.focus());
    };
    window.addEventListener(QUOTE_EVENT, quote);
    return () => window.removeEventListener(QUOTE_EVENT, quote);
  }, [conversationId, update]);

  /** Prépare des pièces jointes (copie, vignettes) ; l’envoi attend qu’elles soient prêtes. */
  const attach = (prepare: () => Promise<PreparedAttachment[]>) => {
    const target = conversationId;
    setPendingAttachments((count) => count + 1);
    void prepare()
      .then((files) =>
        update(target, (previous) => {
          const paths = new Set(previous.attachments.map((item) => item.path));
          return {
            ...previous,
            attachments: [...previous.attachments, ...files.filter((item) => !paths.has(item.path))].slice(
              0,
              MAX_ATTACHMENTS,
            ),
          };
        }),
      )
      .catch((error) => failure(messages().agent.composer.notAttached, error))
      .finally(() => setPendingAttachments((count) => count - 1));
  };

  // Dans la fenêtre de l’application, le dépôt de fichiers arrive par le système, avec les chemins réels.
  const isLocked = useEffectEvent(() => locked);
  const attachPaths = useEffectEvent((paths: string[]) => attach(() => attachmentsFromPaths(paths)));
  useEffect(() => {
    if (!inTauri) return;
    let stop: (() => void) | undefined;
    let cancelled = false;
    void currentWebview().then(async (webview) => {
      const unlisten = await webview.onDragDropEvent((event) => {
        if (isLocked()) return;
        const { payload } = event;
        // Une page de l’espace qui reçoit des fichiers (`useFileDrop`) prend ceux déposés sur elle ; la conversation,
        // ceux déposés ailleurs dans la fenêtre.
        const elsewhere =
          payload.type !== "leave" && dropWithin !== undefined && !dropIsWithin(dropWithin(), payload.position);
        const toPage = payload.type !== "leave" && (elsewhere || pageTakesDrop(payload.position));
        if (payload.type === "over" || payload.type === "enter") setDragging(!toPage);
        else if (payload.type === "leave") setDragging(false);
        else if (payload.type === "drop") {
          setDragging(false);
          const paths = payload.paths;
          if (!toPage && paths.length) attachPaths(paths);
        }
      });
      if (cancelled) unlisten();
      else stop = unlisten;
    });
    return () => {
      cancelled = true;
      stop?.();
    };
  }, [dropWithin]);

  // Conversation d’une page, ou d’Alfred sur un module : ses `$` et `/` ne proposent que les skills de ce module.
  const scopedId = conversation.origin || conversation.module ? conversation.id : undefined;
  const scopedModule = conversation.module;
  const scope = scopedId ? { conversation: scopedId, module: scopedModule } : undefined;
  const triggers: MentionTrigger[] = TRIGGERS.map(({ char, kind }) => ({
    char,
    label: c.triggers[kind],
    load: (query) =>
      loadComposerReferences(cwd, conversation.provider, kind, query, scope).then(
        (found) =>
          found.map((item) => {
            catalog.current.set(referenceId(item), item);
            return {
              id: referenceId(item),
              label: referenceDisplayName(item),
              description: referenceDetail(item),
              icon: referenceIcon(item),
            };
          }),
        (error) => {
          // Comme dans OneApp, la cause de l’échec part en notification ; la liste dit seulement de réessayer.
          failure(c.searchFailed, error);
          throw error;
        },
      ),
  }));

  // Pendant une réponse, comme dans OneApp : Entrée envoie tout de suite, ⌘/Ctrl+Entrée met le message en file.
  const shownPastes = draft.pastes.filter((paste) => !paste.hidden);
  const pieces = draft.attachments.length + shownPastes.length;
  // Comme dans OneApp : après une erreur ou une interruption, envoyer sans rien écrire relance le dernier message.
  const canResume = !responding && (lastStatus === "error" || lastStatus === "cancelled");

  /**
   * Envoie la saisie (texte et pastilles lus dans le champ, pièces jointes dans le brouillon) ; une dictée y ajoute sa
   * transcription et demande que la réponse soit lue.
   */
  const submit = async (typed?: { text: string; mentions: MentionReference[] }, dictated?: string, queue = false) => {
    if (locked || attaching || sending.current || (typed && sent.current === live)) return;
    const current = read(conversationId);
    const text = typed ? typed.text : current.text;
    const references = typed ? fromMentions(typed.mentions) : current.references;
    if (!dictated && !text.trim() && !current.attachments.length && !current.pastes.length) return;
    const full = dictated ? [text.trim(), dictated].filter(Boolean).join(" ") : text;
    const message: UserMessage = {
      text: full.trim(),
      attachments: current.attachments.map(({ preview: _preview, ...attachment }) => attachment),
      // Dictée : l’agent apprend qu’il doit donner sa phrase à dire (AP-11).
      contexts: dictated ? [...current.pastes, spokenContext()] : current.pastes,
      ...(references.length ? { references: trimComposerReferences(full, references) } : {}),
      ...(dictated ? { spoken: true } : {}),
    };
    // La saisie se vide dès l’envoi ; le message y revient si l’envoi échoue.
    sending.current = true;
    sent.current = live;
    const delivery = withFinally(
      () => {
        clear(conversationId);
        noteUserWords(conversationId, message.text);
        return send(conversationId, message, { now: !queue });
      },
      () => {
        sending.current = false;
      },
    );
    composer.current?.focus();
    try {
      await delivery;
    } catch (error) {
      update(conversationId, (now) => mergeIntoDraft({ ...current, text, references }, now));
      failure(messages().agent.transcript.notSent, error);
    }
  };

  const removePaste = (id: string) =>
    patch(conversationId, { pastes: numberPastes(draft.pastes.filter((item) => item.id !== id)) });
  const removeAttachment = (path: string) =>
    patch(conversationId, { attachments: draft.attachments.filter((item) => item.path !== path) });
  const dictating =
    dictation === "listening" ? partial || c.listening : dictation === "transcribing" ? c.transcribing : undefined;

  const restingPlaceholder = dictating ?? (conversation.turns.length ? c.reply : (placeholder ?? c.placeholder));

  return (
    <>
      {draftsLoadError ? (
        <Alert tone="danger" action={{ label: t.common.retry, onPress: () => void retryDrafts() }}>
          {c.draftsNotLoaded}
        </Alert>
      ) : draftUnreadable ? (
        <Alert tone="danger" action={{ label: t.common.retry, onPress: () => void retryDrafts() }}>
          {c.draftUnreadable}{" "}
          <Link
            onPress={() => void discardUnreadable(conversationId).catch((error) => failure(c.draftNotDeleted, error))}
          >
            {c.deleteDraft}
          </Link>
        </Alert>
      ) : null}
      <WatchLines conversationId={conversationId} />
      <ChatComposer
        ref={composer}
        label={c.messageTo(conversation.title)}
        value={live.text}
        references={live.mentions}
        onChange={type}
        onSubmit={(text, mode, mentions) => void submit({ text, mentions }, undefined, mode === "queue")}
        placeholder={restingPlaceholder}
        // Un travail de fond ne retient pas les messages : l’invite reste celle du repos.
        runningPlaceholder={responding ? dictating : restingPlaceholder}
        triggers={triggers}
        isRunning={responding || stopRunning !== undefined}
        onStop={() =>
          void (responding || !stopRunning ? stop(conversationId) : stopRunning()).catch((error) =>
            failure(messages().agent.list.delegatesNotStopped, error),
          )
        }
        canResume={canResume}
        onResume={() => void retry(conversationId).catch((error) => failure(t.agent.transcript.notSent, error))}
        isPending={attaching}
        isDisabled={locked}
        hasAttachments={pieces > 0}
        onAddFiles={(files) => attach(() => saveBlobs(conversationId, files.slice(0, MAX_ATTACHMENTS)))}
        onPasteLongText={(pasted) =>
          update(conversationId, (previous) => ({
            ...previous,
            pastes: [
              ...previous.pastes,
              {
                id: crypto.randomUUID(),
                title: pasteTitle(previous.pastes.filter((item) => isPasteTitle(item.title)).length + 1),
                text: pasted,
              },
            ],
          }))
        }
        queuePlacement="above"
        queue={
          <QueueList
            queue={queued}
            disabled={locked}
            onChangeText={(item, text) => {
              try {
                editQueued(conversationId, item.id, text);
              } catch (error) {
                failure(c.notEdited, error);
              }
            }}
            onRemove={(item) => unqueue(conversationId, item.id)}
            onSendNow={(item) =>
              void sendQueuedNow(conversationId, item.id).catch((error) => failure(t.agent.transcript.notSent, error))
            }
            onReorder={(ids) => reorderQueued(conversationId, ids)}
          />
        }
        attachments={
          pieces ? (
            <AttachmentList>
              {shownPastes.map((paste) => (
                <AttachmentChip
                  key={paste.id}
                  kind="text"
                  name={paste.title}
                  text={paste.text}
                  onRemove={() => removePaste(paste.id)}
                />
              ))}
              {draft.attachments.map((attachment) => (
                <AttachmentChip
                  key={attachment.path}
                  kind={attachment.preview || isImage(attachment.path) ? "image" : "file"}
                  name={attachment.name}
                  src={attachment.preview}
                  onRemove={() => removeAttachment(attachment.path)}
                />
              ))}
            </AttachmentList>
          ) : null
        }
        trailing={<DictationButton onTranscript={(dictated) => void submit(undefined, dictated)} />}
      />
      {compact ? (
        shownStatus ? (
          <ChatOptions start={shownStatus} />
        ) : null
      ) : (
        <ConversationOptions conversation={conversation} locked={locked} responding={responding} status={shownStatus} />
      )}
    </>
  );
}
