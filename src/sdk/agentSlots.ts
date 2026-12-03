/**
 * Conversations d’agent placées dans une page. La page réserve un emplacement ; la coquille y pose la vraie vue (celle
 * de la page Agent), au-dessus du cadre. Le code de la page ne dessine rien dessus, ne lit pas la saisie, ne donne
 * aucun accord. Il suit seulement la place : taille, partie visible, et ce qui la recouvre (menu, modale de la page).
 */
import { createElement, useEffect, useRef, useState } from "react";
import { emitToShell, onShellEvent, request } from "./index";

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

/** Conversation de la page, sans son texte ni son titre : la page ne lit pas ce que l’utilisateur écrit. */
export interface PageConversation {
  id: string;
  state: "attention" | "error" | "working" | "waiting" | "done" | "idle";
  /** Faux : aucun message encore envoyé. */
  started: boolean;
  createdAt: number;
  updatedAt: number;
}

export const agents = {
  /** Crée une conversation vide. L’utilisateur accorde l’agent à son premier message, jamais avant. */
  create(spec: AgentSpec): Promise<{ id: string }> {
    return request("agents.create", { spec });
  },
  /** Conversations de cette page (et de son panneau), la plus récente d’abord. */
  list(): Promise<PageConversation[]> {
    return request("agents.list");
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

const boxStyle = (height: SlotHeight) =>
  ({
    position: "relative",
    width: "100%",
    minWidth: 0,
    height: height === "fill" ? "100%" : "min(560px, 70vh)",
    minHeight: height === "fill" ? 0 : 320,
    flex: height === "fill" ? "1 1 auto" : "none",
  }) as const;

/** Conversation d’agent : la vue de la page Agent, posée par Alfred à la place de cet élément. */
export function AgentConversation({
  conversation,
  height = "normal",
  onOpen,
}: {
  /** Identifiant rendu par `agents.create` ou `agents.list`. */
  conversation: string;
  height?: SlotHeight;
  /** L’utilisateur a repris la conversation d’un message (« Repartir d’ici ») : la nouvelle est à montrer. */
  onOpen?: (id: string) => void;
}) {
  const { element } = useSlot("conversation", { conversation, height });
  const latest = useRef(onOpen);
  latest.current = onOpen;
  useEffect(
    () =>
      onShellEvent("agentForked", (payload) => {
        const { from, to } = (payload ?? {}) as { from?: string; to?: string };
        if (from === conversation && to) latest.current?.(to);
      }),
    [conversation],
  );
  return createElement("div", { ref: element, style: boxStyle(height), "data-alfred-agent": "conversation" });
}

/** Liste des conversations de la page : ouvrir, renommer, archiver, et « Nouvelle conversation » avec `onCreate`. */
export function AgentConversationList({
  selected,
  height = "normal",
  onOpen,
  onCreate,
}: {
  selected?: string;
  height?: SlotHeight;
  onOpen: (id: string) => void;
  /** Crée une conversation (`agents.create`) ; absent, pas d’action « Nouvelle conversation ». */
  onCreate?: () => void;
}) {
  const { element, slot } = useSlot("list", { selected, height, canCreate: Boolean(onCreate) });
  const latest = useRef({ onOpen, onCreate });
  latest.current = { onOpen, onCreate };
  useEffect(
    () =>
      onShellEvent("agentSlotAction", (payload) => {
        const action = (payload ?? {}) as { slot?: string; open?: string; create?: boolean };
        if (action.slot !== slot) return;
        if (action.open) latest.current.onOpen(action.open);
        if (action.create) latest.current.onCreate?.();
      }),
    [slot],
  );
  return createElement("div", { ref: element, style: boxStyle(height), "data-alfred-agent": "list" });
}
