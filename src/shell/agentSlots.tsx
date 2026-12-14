/**
 * Emplacements réservés par une page pour une conversation d’agent (`AgentConversation`, `AgentConversationList` du
 * SDK). La vue est rendue ici, dans la coquille, au-dessus du cadre : même code que la page Agent, et rien que la page
 * dessine ne peut la couvrir ni la lire.
 *
 * Pourquoi pas un sous-cadre d’Alfred dans la page : le bac à sable du cadre s’applique à ses enfants. Essayé sous
 * Chromium (le moteur de WebView2) : origine opaque, ni stockage, ni modules, ni micro, ni presse-papiers ; et la page
 * peut poser un faux bouton transparent au clic par-dessus un accord, que le sous-cadre reçoit comme un vrai clic.
 *
 * La page ne donne que de la géométrie. Elle ne peut pas s’en servir pour tromper un clic : la vue ne répond que
 * montrée presque entière, assez grande, sans recouvrement, et immobile depuis un instant.
 */
import { type ReactNode, type SyntheticEvent, useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { EmptyState, FrameView } from "socle-ui";
import { useT } from "../i18n";
import { type FrameIdentity, frameServices } from "./frameBridge";

export interface SlotRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface SlotGeometry {
  rect: SlotRect;
  visible: SlotRect;
  covered: SlotRect[];
}

export interface AgentSlot {
  slot: string;
  kind: "conversation" | "list";
  conversation?: string;
  selected?: string;
  fill: boolean;
  canCreate: boolean;
  /** Liste : les conversations de ce document de la page seulement ; absent, toutes, rangées par document. */
  document?: string;
  /**
   * Conversation tenue par Alfred pour le document ouvert (`AgentConversation` avec `agent`) : la vue offre
   * « Nouvelle conversation » et l’historique des conversations de la page.
   */
  managed?: boolean;
  /**
   * Seule conversation de la page, en pleine page : son nom et ses actions vont dans la barre du haut, sans bandeau
   * à elle. Posé par la coquille, jamais par la page.
   */
  topbar?: boolean;
}

/** Emplacements par cadre : au-delà, les suivants sont ignorés. */
export const MAX_SLOTS = 8;
/** Temps d’immobilité avant que la vue réponde : un déplacement sous le pointeur ne vole pas un clic. */
export const SETTLE_MS = 400;
const MIN_SIZE = { conversation: { width: 220, height: 240 }, list: { width: 160, height: 120 } };
/** Part de l’emplacement qui doit être visible pour que la vue réponde. */
const MIN_SHARE = 0.85;

const number = (value: unknown) =>
  typeof value === "number" && Number.isFinite(value) ? Math.max(-100_000, Math.min(100_000, value)) : undefined;

function parseRect(value: unknown): SlotRect | undefined {
  if (!value || typeof value !== "object") return undefined;
  const source = value as Record<string, unknown>;
  const [x, y, width, height] = [number(source.x), number(source.y), number(source.width), number(source.height)];
  if (x === undefined || y === undefined || width === undefined || height === undefined) return undefined;
  return { x, y, width: Math.max(0, width), height: Math.max(0, height) };
}

/** Message `agentSlot` d’un cadre ; mal formé, il est ignoré. */
export function parseSlot(
  payload: unknown,
): { slot: string; removed: true } | { slot: AgentSlot; geometry: SlotGeometry } | undefined {
  if (!payload || typeof payload !== "object") return undefined;
  const source = payload as Record<string, unknown>;
  if (typeof source.slot !== "string" || !/^[a-z0-9]{1,16}$/.test(source.slot)) return undefined;
  if (source.removed === true) return { slot: source.slot, removed: true };
  if (source.kind !== "conversation" && source.kind !== "list") return undefined;
  const rect = parseRect(source.rect);
  const visible = parseRect(source.visible);
  if (!rect || !visible) return undefined;
  const covered = (Array.isArray(source.covered) ? source.covered : []).slice(0, 8).flatMap((item) => {
    const parsed = parseRect(item);
    return parsed ? [parsed] : [];
  });
  const text = (value: unknown) => (typeof value === "string" && value.length <= 100 ? value : undefined);
  return {
    slot: {
      slot: source.slot,
      kind: source.kind,
      conversation: text(source.conversation),
      selected: text(source.selected),
      fill: source.height === "fill",
      canCreate: source.canCreate === true,
      ...(typeof source.document === "string" && source.document.length <= 200 ? { document: source.document } : {}),
      ...(source.kind === "conversation" && source.managed === true ? { managed: true } : {}),
    },
    geometry: { rect, visible, covered },
  };
}

function intersection(left: SlotRect, right: SlotRect): SlotRect {
  const x = Math.max(left.x, right.x);
  const y = Math.max(left.y, right.y);
  return {
    x,
    y,
    width: Math.max(0, Math.min(left.x + left.width, right.x + right.width) - x),
    height: Math.max(0, Math.min(left.y + left.height, right.y + right.height) - y),
  };
}

const area = ({ width, height }: SlotRect) => width * height;

/** Place montrée à l’écran, et si la vue peut recevoir clics et frappe. */
export function slotState(kind: AgentSlot["kind"], { rect, visible, covered }: SlotGeometry, frame: SlotRect) {
  const shown = intersection(intersection(rect, visible), frame);
  const holes = covered.map((hole) => intersection(hole, shown)).filter((hole) => area(hole) > 0);
  // Un voile (modale de la page) couvre tout : la vue disparaît le temps qu’il est là.
  const hidden = area(shown) < 400 || holes.some((hole) => area(hole) >= area(shown) * 0.9);
  const min = MIN_SIZE[kind];
  const large = rect.width >= min.width && rect.height >= min.height;
  return {
    shown,
    holes,
    hidden,
    large,
    interactive: !hidden && large && holes.length === 0 && area(shown) >= area(rect) * MIN_SHARE,
  };
}

/** Découpe de la vue : la partie visible, moins ce que la page pose dessus (ses menus restent lisibles). */
export function clipPath(rect: SlotRect, shown: SlotRect, holes: readonly SlotRect[]): string {
  const box = ({ x, y, width, height }: SlotRect) => {
    const left = x - rect.x;
    const top = y - rect.y;
    return `M${left} ${top}h${width}v${height}h${-width}Z`;
  };
  return `path(evenodd, "${[shown, ...holes].map(box).join("")}")`;
}

function SlotBox({
  slot,
  geometry,
  container,
  active,
  children,
}: {
  slot: AgentSlot;
  geometry: SlotGeometry;
  container: HTMLElement | null;
  active: boolean;
  children: ReactNode;
}) {
  const t = useT();
  const frame: SlotRect = { x: 0, y: 0, width: container?.clientWidth ?? 0, height: container?.clientHeight ?? 0 };
  const state = slotState(slot.kind, geometry, frame);
  const { rect } = geometry;
  const place = `${rect.x},${rect.y},${rect.width},${rect.height},${state.hidden},${state.holes.length}`;
  // Instant du dernier déplacement : un clic qui le suit de trop près est ignoré.
  const moved = useRef({ place: "", at: 0 });
  useLayoutEffect(() => {
    if (moved.current.place !== place) moved.current = { place, at: performance.now() };
  }, [place]);
  const guard = (event: SyntheticEvent) => {
    if (performance.now() - moved.current.at >= SETTLE_MS) return;
    event.preventDefault();
    event.stopPropagation();
  };
  const ready = active && state.interactive;
  const box = useRef<HTMLDivElement>(null);
  // `inert` retire le focus : la saisie en cours le retrouve quand la vue répond de nouveau.
  const focused = useRef<HTMLElement | null>(null);
  useLayoutEffect(() => {
    if (ready) {
      const target = focused.current;
      focused.current = null;
      if (target?.isConnected && document.activeElement === document.body) target.focus({ preventScroll: true });
      return;
    }
    const current = document.activeElement;
    if (current instanceof HTMLElement && box.current?.contains(current)) focused.current = current;
  }, [ready]);
  return (
    <FrameView.Layer
      layerRef={box}
      name={slot.kind}
      isInert={!ready}
      onPointerDownCapture={guard}
      onMouseDownCapture={guard}
      onClickCapture={guard}
      rect={rect}
      isHidden={state.hidden || !active}
      clip={clipPath(rect, state.shown, state.holes)}
    >
      {state.large ? (
        children
      ) : (
        <EmptyState size="compact" title={t.shell.conversation} description={t.shell.page.enlargeConversation} />
      )}
    </FrameView.Layer>
  );
}

/** Vues posées sur les emplacements d’un cadre. `shown` faux : page gardée montée, masquée. */
export function AgentSlots({
  identity,
  slots,
  shown,
  container,
  onAction,
}: {
  identity: FrameIdentity;
  slots: ReadonlyMap<string, { slot: AgentSlot; geometry: SlotGeometry }>;
  shown: boolean;
  container: HTMLElement | null;
  onAction: (slot: string, action: { open?: string; document?: string; create?: true }) => void;
}) {
  const [, resized] = useState(0);
  useEffect(() => {
    if (!container) return;
    const observer = new ResizeObserver(() => resized((count) => count + 1));
    observer.observe(container);
    return () => observer.disconnect();
  }, [container]);
  if (!slots.size || !frameServices.renderAgentSlot) return null;
  const conversations = [...slots.values()].filter(({ slot }) => slot.kind === "conversation");
  const alone = conversations.length === 1 && conversations[0]?.slot.fill && identity.kind === "page";
  return (
    <>
      {[...slots.values()]
        .map(({ slot: placed, geometry }) => ({
          slot: alone && placed.kind === "conversation" ? { ...placed, topbar: true } : placed,
          geometry,
        }))
        .map(({ slot, geometry }) => (
          <SlotBox key={slot.slot} slot={slot} geometry={geometry} container={container} active={shown}>
            {frameServices.renderAgentSlot?.(identity, slot, shown, (action) => onAction(slot.slot, action))}
          </SlotBox>
        ))}
    </>
  );
}

type Slots = Map<string, { slot: AgentSlot; geometry: SlotGeometry }>;

/** Emplacements d’un cadre, d’après ses messages. */
export function useAgentSlots() {
  const [slots, setSlots] = useState<Slots>(() => new Map());
  const receive = useCallback((payload: unknown) => {
    const parsed = parseSlot(payload);
    if (!parsed) return;
    setSlots((current) => {
      const next = new Map(current);
      if ("removed" in parsed) {
        if (!next.delete(parsed.slot)) return current;
        return next;
      }
      if (!next.has(parsed.slot.slot) && next.size >= MAX_SLOTS) return current;
      next.set(parsed.slot.slot, parsed);
      return next;
    });
  }, []);
  const clear = useCallback(() => setSlots((current) => (current.size ? new Map() : current)), []);
  return { slots, receive, clear };
}
