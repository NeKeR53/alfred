/**
 * Conversations d’agent placées dans une page. La page réserve un emplacement ; la coquille y pose la vraie vue (celle
 * de la page Agent), au-dessus du cadre. Le code de la page ne dessine rien dessus, ne lit pas la saisie, ne donne
 * aucun accord. Il suit seulement la place : taille, partie visible, et ce qui la recouvre (menu, modale de la page).
 */
import { createElement, type RefObject, useEffect, useRef, useState } from "react";
import { Stack } from "socle-ui";
import { emitToShell, onShellEvent, request } from "./bridge";

/** Agent d’une conversation : figé à sa création. Mêmes champs que `agent` d’une page dans `module.json`. */
export interface AgentSpec {
  /** Rôle de l’agent. */
  instruction: string;
  /** Seules fonctions qu’il appelle : `"fonction"`, `"module/fonction"` ou `{ name, input }` (entrées imposées). */
  functions?: Array<string | { name: string; input: Record<string, unknown> }>;
  /** Dossier de travail accordé au module ; absent, le dossier du module. */
  folder?: { id: string; path?: string };
  /** Choix de départ ; celui de l’utilisateur pour cette page l’emporte. `model` et `effort` demandent `provider`. */
  provider?: "claude" | "codex" | "opencode";
  model?: string;
  effort?: string;
  /** Autonomie de départ : `accord` (défaut) ou `espace-de-travail`. */
  mode?: "accord" | "espace-de-travail";
  /** Questions d’exemple, 4 au plus. */
  suggestions?: string[];
}

/**
 * Document de la page sur lequel porte une conversation : un identifiant propre à la page (chemin, clé de ligne) et
 * le titre montré dans la liste des conversations. La conversation est enregistrée avec lui : la page retrouve les
 * conversations d’un document, et la liste rend le document avec la conversation ouverte.
 */
export interface ConversationDocument {
  /** 200 caractères au plus. */
  id: string;
  /** Absent : l’identifiant. */
  title?: string;
}

/** Conversation de la page, sans son texte ni son titre : la page ne lit pas ce que l’utilisateur écrit. */
export interface PageConversation {
  id: string;
  state: "attention" | "error" | "working" | "waiting" | "done" | "idle";
  /** Faux : aucun message encore envoyé. */
  started: boolean;
  createdAt: number;
  updatedAt: number;
  /** Document donné à la création. */
  document?: { id: string; title: string };
}

export const agents = {
  /**
   * Crée une conversation vide. L’utilisateur accorde l’agent à son premier message, jamais avant. `document` : la
   * conversation porte sur ce document de la page, et reste liée à lui.
   */
  create(spec: AgentSpec, options: { document?: ConversationDocument } = {}): Promise<{ id: string }> {
    return request("agents.create", { spec, ...(options.document ? { document: options.document } : {}) });
  },
  /** Conversations de cette page (et de son panneau), la plus récente d’abord ; `document` : celles de ce document. */
  list(options: { document?: string } = {}): Promise<PageConversation[]> {
    return request("agents.list", options.document === undefined ? {} : { document: options.document });
  },
  /** Ouvre une conversation de cette page dans la page Agent. */
  open(id: string): Promise<void> {
    return request("agents.open", { id });
  },
  /** Appelé quand une conversation de la page est créée, archivée ou change d’état. */
  onChange(handler: () => void): () => void {
    return onShellEvent("agentsChanged", handler);
  },
};

/** Conversations de la page, tenues à jour ; `undefined` tant qu’elles ne sont pas lues. */
export function useAgentConversations(): { data?: PageConversation[]; error?: string } {
  const [state, setState] = useState<{ data?: PageConversation[]; error?: string }>({});
  useEffect(() => {
    let active = true;
    const read = () =>
      agents.list().then(
        (data) => active && setState({ data }),
        (error: unknown) =>
          active && setState((known) => ({ ...known, error: error instanceof Error ? error.message : String(error) })),
      );
    void read();
    const stop = agents.onChange(() => void read());
    return () => {
      active = false;
      stop();
    };
  }, []);
  return state;
}

/**
 * Conversation du document ouvert dans la page. Changer de document change de conversation : celle du document
 * utilisée en dernier, sinon une nouvelle, créée vide (rien n’est accordé avant le premier message). Revenir au
 * document rend sa conversation. `start` en commence une autre pour ce document ; `open` en reprend une ancienne,
 * même d’un autre document (celui que rend `AgentConversationList`) : elle s’ouvre quand la page passe à ce document.
 * `document` absent : rien n’est ouvert.
 */
export function useDocumentConversation(
  document: ConversationDocument | undefined,
  spec: AgentSpec,
): {
  /** Conversation à montrer dans `AgentConversation` ; `undefined` tant qu’elle n’est pas prête. */
  conversation?: string;
  /** Conversations du document, la plus récente d’abord. */
  conversations?: PageConversation[];
  start: () => Promise<void>;
  open: (id: string, document?: string) => void;
  error?: string;
} {
  const id = document?.id;
  const [state, setState] = useState<{
    document?: string;
    conversation?: string;
    conversations?: PageConversation[];
    error?: string;
  }>({});
  const latest = useRef({ document, spec });
  latest.current = { document, spec };
  // Conversation choisie pour un document, peut-être avant que la page l’ouvre.
  const chosen = useRef<{ document: string; conversation: string } | undefined>(undefined);
  const create = async () => {
    const current = latest.current;
    if (!current.document) return undefined;
    return (await agents.create(current.spec, { document: current.document })).id;
  };
  // biome-ignore lint/correctness/useExhaustiveDependencies: seul le document choisit la conversation.
  useEffect(() => {
    if (id === undefined) return;
    let active = true;
    const message = (error: unknown) => (error instanceof Error ? error.message : String(error));
    const read = () =>
      agents.list({ document: id }).then(
        (conversations) => active && setState((known) => (known.document === id ? { ...known, conversations } : known)),
        (error: unknown) => active && setState((known) => ({ ...known, error: message(error) })),
      );
    setState({ document: id });
    // La plus récente du document (un brouillon vide compris), sinon une nouvelle.
    agents
      .list({ document: id })
      .then(async (conversations) => {
        const wanted = chosen.current?.document === id ? chosen.current.conversation : undefined;
        const conversation =
          (wanted && conversations.some((item) => item.id === wanted) ? wanted : conversations[0]?.id) ??
          (await create());
        if (!active) return;
        // Une conversation créée est relue par `onChange`.
        setState({ document: id, conversation, conversations });
      })
      .catch((error: unknown) => active && setState({ document: id, error: message(error) }));
    const stop = agents.onChange(() => void read());
    return () => {
      active = false;
      stop();
    };
  }, [id]);
  const shown = state.document === id ? state : {};
  return {
    conversation: shown.conversation,
    conversations: shown.conversations,
    error: shown.error,
    start: async () => {
      // La conversation montrée est encore vide : c’est déjà une nouvelle conversation.
      if (shown.conversations?.some((item) => item.id === shown.conversation && !item.started)) return;
      const conversation = await create();
      if (conversation) setState((known) => (known.document === id ? { ...known, conversation } : known));
    },
    open: (conversation: string, document?: string) => {
      const target = document ?? id;
      if (target === undefined) return;
      chosen.current = { document: target, conversation };
      setState((known) => (known.document === target ? { ...known, conversation } : known));
    },
  };
}

interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

let sequence = 0;

const rectOf = ({ left, top, width, height }: DOMRect): Rect => ({
  x: Math.round(left),
  y: Math.round(top),
  width: Math.round(width),
  height: Math.round(height),
});

/** Partie de l’élément que ses conteneurs défilants et le cadre laissent voir. */
function visiblePart(element: HTMLElement): Rect {
  let { left, top, right, bottom } = element.getBoundingClientRect();
  for (let parent = element.parentElement; parent; parent = parent.parentElement) {
    if (getComputedStyle(parent).overflow === "visible") continue;
    const box = parent.getBoundingClientRect();
    left = Math.max(left, box.left);
    top = Math.max(top, box.top);
    right = Math.min(right, box.right);
    bottom = Math.min(bottom, box.bottom);
  }
  left = Math.max(left, 0);
  top = Math.max(top, 0);
  right = Math.min(right, window.innerWidth);
  bottom = Math.min(bottom, window.innerHeight);
  return {
    x: Math.round(left),
    y: Math.round(top),
    width: Math.round(Math.max(0, right - left)),
    height: Math.round(Math.max(0, bottom - top)),
  };
}

const SAMPLES = 12;

/** Ce que la page pose par-dessus l’emplacement (menu, modale) : la coquille y découpe la vue. */
function coverings(element: HTMLElement, visible: Rect): Rect[] {
  const found = new Set<Element>();
  for (let row = 0; row < SAMPLES; row += 1)
    for (let column = 0; column < SAMPLES; column += 1) {
      const hit = document.elementFromPoint(
        visible.x + ((column + 0.5) * visible.width) / SAMPLES,
        visible.y + ((row + 0.5) * visible.height) / SAMPLES,
      );
      if (!hit || hit === element || element.contains(hit) || hit.contains(element)) continue;
      let root: Element = hit;
      while (root.parentElement && !root.parentElement.contains(element)) root = root.parentElement;
      found.add(root === hit || root.getBoundingClientRect().width ? root : hit);
    }
  return [...found].slice(0, 8).map((node) => rectOf(node.getBoundingClientRect()));
}

/**
 * Une modale de la page garde le focus chez elle : quand l’utilisateur clique dans la conversation posée par la
 * coquille, le cadre perd le focus et la modale le reprendrait aussitôt. Dans une modale, une perte de focus sans
 * destination attend donc de savoir si tout le cadre l’a perdu : si non, elle est rendue telle quelle.
 */
let slots = 0;
let replayed: Event | null = null;
function keepFocusOut(event: FocusEvent) {
  const { target } = event;
  if (event === replayed || event.relatedTarget !== null) return;
  if (!(target instanceof Element) || !target.closest('[role="dialog"], [role="alertdialog"]')) return;
  event.stopImmediatePropagation();
  queueMicrotask(() =>
    requestAnimationFrame(() => {
      if (!document.hasFocus() || !target.isConnected) return;
      replayed = new FocusEvent("focusout", { bubbles: true, composed: true });
      target.dispatchEvent(replayed);
      replayed = null;
    }),
  );
}
function holdFocus() {
  if (slots === 0) window.addEventListener("focusout", keepFocusOut, true);
  slots += 1;
  return () => {
    slots -= 1;
    if (slots === 0) window.removeEventListener("focusout", keepFocusOut, true);
  };
}

/** Signale l’emplacement à la coquille, à chaque changement de place, de visibilité ou de recouvrement. */
function useSlot(kind: "conversation" | "list", params: Record<string, unknown>) {
  const element = useRef<HTMLDivElement>(null);
  const [slot] = useState(() => {
    sequence += 1;
    return `e${sequence}`;
  });
  const key = JSON.stringify(params);
  useEffect(holdFocus, []);
  useEffect(() => {
    let frame = 0;
    let last = "";
    let dirty = true;
    const tick = () => {
      const node = element.current;
      if (node) {
        const rect = rectOf(node.getBoundingClientRect());
        const visible = visiblePart(node);
        const place = JSON.stringify([rect, visible]);
        if (dirty || !last.startsWith(place)) {
          dirty = false;
          const covered = visible.width && visible.height ? coverings(node, visible) : [];
          const next = `${place}${JSON.stringify(covered)}`;
          if (next !== last) {
            last = next;
            emitToShell("agentSlot", { slot, kind, ...JSON.parse(key), rect, visible, covered });
          }
        }
      }
      frame = requestAnimationFrame(tick);
    };
    const changed = new MutationObserver(() => {
      dirty = true;
    });
    changed.observe(document.body, { subtree: true, childList: true, attributes: true });
    // Une animation (modale, menu) se termine sans mutation.
    const settle = () => {
      dirty = true;
    };
    document.addEventListener("transitionend", settle, true);
    document.addEventListener("animationend", settle, true);
    frame = requestAnimationFrame(tick);
    return () => {
      cancelAnimationFrame(frame);
      changed.disconnect();
      document.removeEventListener("transitionend", settle, true);
      document.removeEventListener("animationend", settle, true);
      emitToShell("agentSlot", { slot, removed: true });
    };
  }, [slot, kind, key]);
  return { element, slot };
}

/** `fill` : toute la place du conteneur (pleine page). `normal` : 560 px, 70 % de la fenêtre au plus. */
export type SlotHeight = "fill" | "normal";

/**
 * Emplacement de la conversation : un `Stack` de socle-ui, sans style d’Alfred. `fill` prend la place restante ;
 * `normal` a la hauteur de 70 % de la fenêtre, entre 320 et 560 px, recalculée quand la fenêtre change de taille.
 */
function normalHeight() {
  return Math.round(Math.max(320, Math.min(560, window.innerHeight * 0.7)));
}

function useSlotBox(height: SlotHeight, element: RefObject<HTMLDivElement | null>, name: string) {
  const [px, setPx] = useState(normalHeight);
  useEffect(() => {
    if (height === "fill") return;
    const resize = () => setPx(normalHeight());
    window.addEventListener("resize", resize);
    return () => window.removeEventListener("resize", resize);
  }, [height]);
  return createElement(Stack, {
    rootRef: element,
    "data-test": name,
    ...(height === "fill" ? { fill: true } : { height: px }),
  });
}

/** Spécification vide : une conversation donnée par son identifiant n’en crée aucune. */
const NO_AGENT: AgentSpec = { instruction: "" };

/**
 * Conversation d’agent : la vue de la page Agent, posée par Alfred à la place de cet élément.
 *
 * La vue a toujours « Nouvelle conversation » (même agent, même document) et « Conversations de la page »
 * (l’historique, rangé par document). Deux façons de s’en servir :
 * - `conversation` : la page choisit la conversation montrée (`agents.create`, `agents.list`).
 * - `agent` et `document` : Alfred tient la conversation du document ouvert. Changer de document change de
 *   conversation, y revenir rend la sienne ; chacune est enregistrée avec son document. La vue a d’elle-même
 *   « Nouvelle conversation » et « Conversations de la page » (l’historique, rangé par document) ; reprendre une
 *   conversation d’un autre document appelle `onOpenDocument`, pour que la page rouvre ce document.
 */
export function AgentConversation({
  conversation,
  agent,
  document,
  height = "normal",
  onOpen,
  onOpenDocument,
}: {
  /** Identifiant rendu par `agents.create` ou `agents.list`. */
  conversation?: string;
  /** Agent des conversations tenues par Alfred (avec `document`). */
  agent?: AgentSpec;
  /** Document ouvert dans la page : sa conversation est montrée. */
  document?: ConversationDocument;
  height?: SlotHeight;
  /**
   * Autre conversation de la page à montrer : née de « Repartir d’ici » ou de « Nouvelle conversation », ou reprise
   * dans « Conversations de la page ». Inutile avec `agent` et `document` : Alfred la montre.
   */
  onOpen?: (id: string) => void;
  /** L’utilisateur a repris, dans l’historique, une conversation d’un autre document : la page ouvre ce document. */
  onOpenDocument?: (id: string) => void;
}) {
  const managed = conversation === undefined && agent !== undefined;
  const held = useDocumentConversation(managed ? document : undefined, agent ?? NO_AGENT);
  const shown = managed ? (held.conversation ?? "") : (conversation ?? "");
  const { element, slot } = useSlot("conversation", {
    conversation: shown,
    height,
    ...(managed ? { managed: true } : {}),
  });
  const latest = useRef({ onOpen, onOpenDocument, held, managed, document: document?.id });
  latest.current = { onOpen, onOpenDocument, held, managed, document: document?.id };
  useEffect(
    () =>
      onShellEvent("agentForked", (payload) => {
        const { from, to } = (payload ?? {}) as { from?: string; to?: string };
        if (from !== shown || !to) return;
        if (latest.current.managed) latest.current.held.open(to);
        latest.current.onOpen?.(to);
      }),
    [shown],
  );
  useEffect(
    () =>
      onShellEvent("agentSlotAction", (payload) => {
        const action = (payload ?? {}) as { slot?: string; open?: string; document?: string; create?: boolean };
        const current = latest.current;
        if (action.slot !== slot) return;
        if (current.managed && action.create) void current.held.start();
        if (action.open) {
          // Reprise depuis l’historique de la page : tenue par Alfred, elle s’ouvre d’elle-même ; sinon la page la
          // reçoit par `onOpen`. Une conversation d’un autre document le fait rouvrir.
          if (current.managed) current.held.open(action.open, action.document);
          else current.onOpen?.(action.open);
          if (action.document && action.document !== current.document) current.onOpenDocument?.(action.document);
        }
      }),
    [slot],
  );
  return useSlotBox(height, element, "alfred-agent-conversation");
}

/**
 * Liste des conversations de la page : ouvrir, renommer, archiver, et « Nouvelle conversation » avec `onCreate`.
 * Sans `document`, toutes les conversations, rangées sous leur document ; ouvrir une conversation rend aussi son
 * document, pour que la page le rouvre avec elle. Avec `document`, seulement celles de ce document.
 */
export function AgentConversationList({
  selected,
  height = "normal",
  document,
  onOpen,
  onCreate,
}: {
  selected?: string;
  height?: SlotHeight;
  /** Identifiant du document dont montrer les conversations. */
  document?: string;
  onOpen: (id: string, document?: string) => void;
  /** Crée une conversation (`agents.create`) ; absent, pas d’action « Nouvelle conversation ». */
  onCreate?: () => void;
}) {
  const { element, slot } = useSlot("list", {
    selected,
    height,
    canCreate: Boolean(onCreate),
    ...(document === undefined ? {} : { document }),
  });
  const latest = useRef({ onOpen, onCreate });
  latest.current = { onOpen, onCreate };
  useEffect(
    () =>
      onShellEvent("agentSlotAction", (payload) => {
        const action = (payload ?? {}) as { slot?: string; open?: string; document?: string; create?: boolean };
        if (action.slot !== slot) return;
        if (action.open) latest.current.onOpen(action.open, action.document);
        if (action.create) latest.current.onCreate?.();
      }),
    [slot],
  );
  return useSlotBox(height, element, "alfred-agent-list");
}
