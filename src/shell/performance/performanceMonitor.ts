/**
 * Moniteur de performance de la fenêtre principale : il garde en mémoire, sur des tampons bornés, ce que montre la page
 * « Performance » et ce que reprend son rapport exporté. Les mesures viennent de `performanceMetrics` (navigations,
 * premier contenu, requêtes), de `reactRenderTracker` (rendus et montages par composant), des observateurs du navigateur
 * (images longues, interactions) et d’un relevé par seconde (mémoire JS, nœuds DOM, écouteurs). Rien n’y est une donnée
 * métier : des noms de composants, de pages, de types d’événements et des durées.
 *
 * Une mesure ne doit jamais faire tomber l’interface : chaque observateur est installé sous `try`.
 */

/** Durée d’un relevé : une seconde. */
const sampleIntervalMs = 1_000;
/** 30 minutes de relevés, une par seconde. */
const maxSamples = 1_800;
/** Borne de chaque liste d’événements détaillés. */
const maxRecords = 400;
/** Une image au-delà de ce délai fait sauter une image à 20 im/s : c’est une « image longue » (LoAF). */
const longFrameMs = 50;
/** Interaction gardée au-delà de ce délai (clic, touche) : au-delà de 100 ms, elle se ressent. */
const slowInteractionMs = 100;
/** Rendu React gardé au-delà de ce délai : il dépasse une image à 60 im/s. */
const slowCommitMs = 16;

export type MonitorSample = {
  /** Instant du relevé, en ms depuis l’ouverture de la fenêtre (`performance.now()`). */
  t: number;
  /** Mémoire JS utilisée, en octets ; absente hors de Chromium (WebView2). */
  heapBytes?: number;
  domNodes: number;
  listeners: number;
  /** Temps passé dans les rendus React pendant la seconde, en ms. */
  renderMs: number;
  commits: number;
  /** Temps bloqué par les images longues pendant la seconde, en ms. */
  blockedMs: number;
  view?: string;
};

export type MonitorEventKind =
  | "navigation"
  | "firstContent"
  | "slowForegroundRequest"
  | "slowBackgroundRequest"
  | "startup";

export type MonitorEvent = { t: number; kind: MonitorEventKind; durationMs: number; subject?: string };

export type MonitorCommit = {
  t: number;
  durationMs: number;
  view?: string;
  /** Les composants qui ont pris le plus de temps propre dans ce rendu. */
  top: Array<{ name: string; selfMs: number }>;
  rendered: number;
  mounted: number;
};

export type MonitorFrame = {
  t: number;
  durationMs: number;
  blockingMs: number;
  /** Calcul des styles et mise en page de l’image (CSS lourd, DOM volumineux). */
  styleLayoutMs: number;
  /** Mises en page forcées par un script (lecture de taille après écriture). */
  forcedLayoutMs: number;
  scripts: Array<{ name: string; durationMs: number }>;
  view?: string;
};

export type MonitorInteraction = {
  t: number;
  type: string;
  target: string;
  durationMs: number;
  /** Attente avant le traitement : le fil était occupé. */
  inputDelayMs: number;
  /** Gestionnaires d’événements et rendu React. */
  processingMs: number;
  /** Style, mise en page, peinture et composition jusqu’à l’image affichée. */
  presentationMs: number;
  view?: string;
};

export type ComponentStats = {
  name: string;
  renders: number;
  mounts: number;
  unmounts: number;
  /** Temps propre total (sans les enfants), en ms ; 0 sans la build de profilage. */
  selfMs: number;
  maxSelfMs: number;
};

export type MonitorCapabilities = {
  memory: boolean;
  longFrames: boolean;
  longTasks: boolean;
  interactions: boolean;
  /** Durées de rendu par composant (build de profilage de React). */
  renderTimings: boolean;
  /** Rendus et montages par composant (crochet de React installé avant son chargement). */
  renderCounts: boolean;
  listeners: boolean;
};

type Listener = () => void;

const state = {
  startedAt: 0,
  view: undefined as string | undefined,
  samples: [] as MonitorSample[],
  events: [] as MonitorEvent[],
  commits: [] as MonitorCommit[],
  frames: [] as MonitorFrame[],
  interactions: [] as MonitorInteraction[],
  components: new Map<string, ComponentStats>(),
  listenerTypes: new Map<string, number>(),
  listenerTotal: 0,
  capabilities: {
    memory: false,
    longFrames: false,
    longTasks: false,
    interactions: false,
    renderTimings: false,
    renderCounts: false,
    listeners: false,
  } satisfies MonitorCapabilities as MonitorCapabilities,
  // Cumuls de la seconde en cours, versés dans le relevé suivant.
  pendingRenderMs: 0,
  pendingCommits: 0,
  pendingBlockedMs: 0,
  version: 0,
  dirty: false,
};

const listeners = new Set<Listener>();
let started = false;

function push<T>(list: T[], item: T, max = maxRecords) {
  list.push(item);
  if (list.length > max) list.splice(0, list.length - max);
}

let lastSample = 0;

/**
 * Une mesure a changé. Le relevé (mémoire, DOM, écouteurs, rendus de la seconde) suit l’activité, au plus une fois par
 * seconde : rendus React, images longues, interactions. Fenêtre au repos, rien ne bouge, donc aucun relevé et aucune
 * minuterie.
 */
function changed() {
  state.dirty = true;
  if (!started || document.hidden) return;
  if (performance.now() - lastSample >= sampleIntervalMs) sample();
}

/** Mesures qui ont échoué : montrées par le moniteur et reprises dans le rapport, jamais tues. */
const failures: Array<{ t: number; where: string; message: string }> = [];

/** Inscrit un échec d’une mesure : elle manque au moniteur, qui le dit. Une mesure ne fait jamais tomber l’app. */
/**
 * `where` : où la mesure a échoué. Une clé de `performance.failureWhere` (« listeners », « gpu »…) est nommée dans la
 * langue de l’interface par le moniteur ; un autre nom (celui d’un observateur) s’affiche tel quel.
 */
export function recordMonitorFailure(where: string, cause: unknown) {
  push(failures, { t: performance.now(), where, message: cause instanceof Error ? cause.message : String(cause) }, 50);
  state.dirty = true;
}

/** Prévient la page au plus une fois par seconde : elle ne doit pas peser sur ce qu’elle mesure. */
function publish() {
  if (!state.dirty) return;
  state.dirty = false;
  state.version += 1;
  for (const listener of listeners) listener();
}

export function subscribeMonitor(listener: Listener) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export const monitorVersion = () => state.version;

/** Page affichée, rattachée à chaque mesure. */
export function setMonitorView(view: string | undefined) {
  state.view = view;
}

/** Inscrit une mesure de `performanceMetrics` : navigation, premier contenu, requête lente, démarrage. */
export function recordMonitorEvent(kind: MonitorEventKind, durationMs: number, subject?: string) {
  push(state.events, { t: performance.now(), kind, durationMs, subject });
  changed();
}

/** Inscrit un rendu React : appelé par `reactRenderTracker` à chaque validation. */
export function recordMonitorCommit(commit: {
  durationMs: number;
  timed: boolean;
  components: Array<{ name: string; selfMs: number; mounted: boolean }>;
}) {
  state.capabilities.renderCounts = true;
  if (commit.timed) state.capabilities.renderTimings = true;
  state.pendingCommits += 1;
  state.pendingRenderMs += commit.durationMs;
  let mounted = 0;
  for (const { name, selfMs, mounted: isMount } of commit.components) {
    let stats = state.components.get(name);
    if (!stats) {
      stats = { name, renders: 0, mounts: 0, unmounts: 0, selfMs: 0, maxSelfMs: 0 };
      state.components.set(name, stats);
    }
    stats.renders += 1;
    stats.selfMs += selfMs;
    if (selfMs > stats.maxSelfMs) stats.maxSelfMs = selfMs;
    if (isMount) {
      stats.mounts += 1;
      mounted += 1;
    }
  }
  if (commit.durationMs >= slowCommitMs) {
    const top = [...commit.components]
      .sort((a, b) => b.selfMs - a.selfMs)
      .slice(0, 5)
      .map(({ name, selfMs }) => ({ name, selfMs }));
    push(state.commits, {
      t: performance.now(),
      durationMs: commit.durationMs,
      view: state.view,
      top,
      rendered: commit.components.length,
      mounted,
    });
  }
  changed();
}

/** Démontage d’un composant : les instances vivantes (montages − démontages) révèlent une fuite. */
export function recordMonitorUnmount(name: string) {
  const stats = state.components.get(name);
  if (stats) {
    stats.unmounts += 1;
    changed();
  }
}

// --- Écouteurs d’événements ------------------------------------------------------------------------------------------

type ListenerKey = string;
const registered = new WeakMap<EventTarget, Map<ListenerKey, Set<unknown>>>();

function countListener(type: string, delta: number) {
  state.listenerTotal += delta;
  const next = (state.listenerTypes.get(type) ?? 0) + delta;
  if (next > 0) state.listenerTypes.set(type, next);
  else state.listenerTypes.delete(type);
}

function captureOf(options: boolean | AddEventListenerOptions | EventListenerOptions | undefined) {
  return typeof options === "boolean" ? options : Boolean(options?.capture);
}

/**
 * Compte les écouteurs actifs par type, posés depuis l’ouverture : un nombre qui grimpe à chaque navigation est une
 * fuite. Les écouteurs `once` ne sont pas comptés (ils se retirent seuls) ; ceux d’un `signal` sont décomptés à son
 * abandon.
 */
function installListenerCounter() {
  if (typeof EventTarget === "undefined") return;
  const proto = EventTarget.prototype;
  const add = proto.addEventListener;
  const remove = proto.removeEventListener;
  proto.addEventListener = function patchedAdd(this: EventTarget, type, listener, options) {
    add.call(this, type, listener, options);
    try {
      if (!listener || (typeof options === "object" && options?.once)) return;
      const key = `${type}|${captureOf(options) ? 1 : 0}`;
      let byKey = registered.get(this);
      if (!byKey) {
        byKey = new Map();
        registered.set(this, byKey);
      }
      let set = byKey.get(key);
      if (!set) {
        set = new Set();
        byKey.set(key, set);
      }
      if (set.has(listener)) return;
      set.add(listener);
      countListener(type, 1);
      const signal = typeof options === "object" ? options?.signal : undefined;
      if (signal) {
        add.call(signal, "abort", () => {
          if (registered.get(this)?.get(key)?.delete(listener)) countListener(type, -1);
        });
      }
    } catch (cause) {
      // Le compte ne doit jamais empêcher la pose d’un écouteur.
      recordMonitorFailure("listeners", cause);
    }
  };
  proto.removeEventListener = function patchedRemove(this: EventTarget, type, listener, options) {
    remove.call(this, type, listener, options);
    try {
      if (
        listener &&
        registered
          .get(this)
          ?.get(`${type}|${captureOf(options) ? 1 : 0}`)
          ?.delete(listener)
      )
        countListener(type, -1);
    } catch (cause) {
      recordMonitorFailure("listeners", cause);
    }
  };
  state.capabilities.listeners = true;
}

// --- Observateurs du navigateur --------------------------------------------------------------------------------------

type ScriptTiming = {
  duration: number;
  invoker?: string;
  sourceFunctionName?: string;
  sourceURL?: string;
  forcedStyleAndLayoutDuration?: number;
};
type LongAnimationFrame = PerformanceEntry & {
  blockingDuration: number;
  renderStart: number;
  styleAndLayoutStart: number;
  scripts: ScriptTiming[];
};
type InteractionTiming = PerformanceEventTiming & { interactionId?: number };

const supports = (type: string) =>
  typeof PerformanceObserver !== "undefined" && Boolean(PerformanceObserver.supportedEntryTypes?.includes(type));

/** Nom court d’un script : sa fonction, ou son déclencheur, et le fichier sans son adresse. */
function scriptName(script: ScriptTiming) {
  const file = script.sourceURL?.split(/[/?#]/).filter(Boolean).pop();
  const what = script.sourceFunctionName || script.invoker || "script";
  return file ? `${what} (${file})` : what;
}

function observeLongFrames() {
  if (supports("long-animation-frame")) {
    new PerformanceObserver((list) => {
      for (const entry of list.getEntries() as LongAnimationFrame[]) {
        const end = entry.startTime + entry.duration;
        const forced = entry.scripts.reduce((sum, script) => sum + (script.forcedStyleAndLayoutDuration ?? 0), 0);
        state.pendingBlockedMs += entry.blockingDuration;
        push(state.frames, {
          t: entry.startTime,
          durationMs: entry.duration,
          blockingMs: entry.blockingDuration,
          styleLayoutMs: entry.styleAndLayoutStart ? end - entry.styleAndLayoutStart : 0,
          forcedLayoutMs: forced,
          scripts: [...entry.scripts]
            .sort((a, b) => b.duration - a.duration)
            .slice(0, 3)
            .map((script) => ({ name: scriptName(script), durationMs: script.duration })),
          view: state.view,
        });
        changed();
      }
    }).observe({ type: "long-animation-frame", buffered: true } as PerformanceObserverInit);
    state.capabilities.longFrames = true;
    return;
  }
  // WebKit (macOS) : seulement les tâches longues, sans détail.
  if (supports("longtask")) {
    new PerformanceObserver((list) => {
      for (const entry of list.getEntries()) {
        if (entry.duration < longFrameMs) continue;
        state.pendingBlockedMs += entry.duration - longFrameMs;
        push(state.frames, {
          t: entry.startTime,
          durationMs: entry.duration,
          blockingMs: entry.duration - longFrameMs,
          styleLayoutMs: 0,
          forcedLayoutMs: 0,
          scripts: [],
          view: state.view,
        });
        changed();
      }
    }).observe({ type: "longtask", buffered: true });
    state.capabilities.longTasks = true;
  }
}

/** Nom d’une cible d’interaction : son rôle et son nom accessible court, jamais une valeur saisie. */
function targetName(target: Node | null | undefined) {
  if (!(target instanceof Element)) return "—";
  const element = target.closest("button, a, [role], input, select, textarea, label") ?? target;
  const role = element.getAttribute("role") ?? element.tagName.toLowerCase();
  const label = element.getAttribute("aria-label") ?? (element instanceof HTMLInputElement ? "" : element.textContent);
  const short = label?.trim().replace(/\s+/g, " ").slice(0, 40);
  return short ? `${role} « ${short} »` : role;
}

function observeInteractions() {
  if (!supports("event")) return;
  const seen = new Map<number, MonitorInteraction>();
  new PerformanceObserver((list) => {
    for (const entry of list.getEntries() as InteractionTiming[]) {
      if (!entry.interactionId || entry.duration < slowInteractionMs) continue;
      // Une interaction (clic) produit plusieurs événements : on garde le plus long.
      const previous = seen.get(entry.interactionId);
      const record: MonitorInteraction = {
        t: entry.startTime,
        type: entry.name,
        target: targetName(entry.target),
        durationMs: entry.duration,
        inputDelayMs: Math.max(0, entry.processingStart - entry.startTime),
        processingMs: Math.max(0, entry.processingEnd - entry.processingStart),
        presentationMs: Math.max(0, entry.startTime + entry.duration - entry.processingEnd),
        view: state.view,
      };
      if (previous) {
        if (previous.durationMs < record.durationMs) Object.assign(previous, record);
      } else {
        push(state.interactions, record);
        if (seen.size >= maxRecords) seen.clear();
        seen.set(entry.interactionId, record);
      }
      changed();
    }
  }).observe({ type: "event", durationThreshold: slowInteractionMs, buffered: true } as PerformanceObserverInit);
  state.capabilities.interactions = true;
}

// --- Relevé par seconde ----------------------------------------------------------------------------------------------

type MemoryInfo = { usedJSHeapSize: number };

function heapBytes() {
  const memory = (performance as Performance & { memory?: MemoryInfo }).memory;
  return memory?.usedJSHeapSize;
}

function sample() {
  lastSample = performance.now();
  const heap = heapBytes();
  if (heap !== undefined) state.capabilities.memory = true;
  push(
    state.samples,
    {
      t: performance.now(),
      heapBytes: heap,
      domNodes: document.getElementsByTagName("*").length,
      listeners: state.listenerTotal,
      renderMs: state.pendingRenderMs,
      commits: state.pendingCommits,
      blockedMs: state.pendingBlockedMs,
      view: state.view,
    },
    maxSamples,
  );
  state.pendingRenderMs = 0;
  state.pendingCommits = 0;
  state.pendingBlockedMs = 0;
  changed();
  publish();
}

/**
 * Démarre le moniteur, une fois par fenêtre principale. Le compte des écouteurs se pose au plus tôt (`main.tsx`) pour
 * voir aussi ceux du démarrage ; un relevé par seconde au plus, porté par l’activité, aucun quand la fenêtre est masquée.
 */
export function startPerformanceMonitor() {
  if (started || typeof window === "undefined") return;
  started = true;
  state.startedAt = performance.now();
  for (const install of [installListenerCounter, observeLongFrames, observeInteractions]) {
    try {
      install();
    } catch (cause) {
      // Un observateur indisponible laisse les autres mesures en place.
      recordMonitorFailure(install.name, cause);
    }
  }
  sample();
}

/** Remet les compteurs à zéro, pour mesurer un parcours précis. Les écouteurs, eux, restent comptés : ils sont vivants. */
export function clearPerformanceMonitor() {
  state.samples = [];
  state.events = [];
  state.commits = [];
  state.frames = [];
  state.interactions = [];
  state.components = new Map();
  state.startedAt = performance.now();
  changed();
  publish();
}

export type MonitorSnapshot = {
  version: number;
  startedAt: number;
  samples: readonly MonitorSample[];
  events: readonly MonitorEvent[];
  commits: readonly MonitorCommit[];
  frames: readonly MonitorFrame[];
  interactions: readonly MonitorInteraction[];
  components: readonly ComponentStats[];
  listenerTypes: ReadonlyArray<{ type: string; count: number }>;
  listenerTotal: number;
  capabilities: MonitorCapabilities;
  failures: ReadonlyArray<{ t: number; where: string; message: string }>;
};

/** Copie de l’état pour l’affichage et le rapport : la page ne lit jamais les tampons vivants. */
let published: MonitorSnapshot | undefined;

/** Instantané de la version publiée, le même objet tant que la version ne change pas (`useSyncExternalStore`). */
export function monitorSnapshot(): MonitorSnapshot {
  if (published?.version !== state.version) published = readMonitor();
  return published;
}

export function readMonitor(): MonitorSnapshot {
  return {
    version: state.version,
    startedAt: state.startedAt,
    samples: [...state.samples],
    events: [...state.events],
    commits: [...state.commits],
    frames: [...state.frames],
    interactions: [...state.interactions],
    components: [...state.components.values()].map((stats) => ({ ...stats })),
    listenerTypes: [...state.listenerTypes].map(([type, count]) => ({ type, count })),
    listenerTotal: state.listenerTotal,
    capabilities: { ...state.capabilities },
    failures: [...failures],
  };
}

/** Pour les tests : force le relevé et la publication sans attendre la seconde. */
export const sampleMonitorNow = sample;
