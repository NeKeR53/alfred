import {
  recordMonitorCommit,
  recordMonitorFailure,
  recordMonitorUnmount,
  startPerformanceMonitor,
} from "./performanceMonitor";

/**
 * Rendus et montages par composant, pour la page « Performance ». React prévient l’outil de développement installé
 * avant lui (`__REACT_DEVTOOLS_GLOBAL_HOOK__`) à chaque validation ; ce module tient ce rôle, en lecture seule. Il doit
 * être importé par `main.tsx` avant `react-dom`.
 *
 * - Toute build : nombre de rendus, de montages et de démontages par composant.
 * - Build de profilage (`react-dom/profiling`, choisie par `vite.config.ts`) : temps propre de chaque composant rendu,
 *   comme l’onglet Profiler des outils React. Le crochet active ce chronométrage pour tout l’arbre.
 *
 * Les noms viennent des fonctions des composants, gardés par `keepNames` dans la build. Seuls les sous-arbres rendus à
 * cette validation sont parcourus, comme le fait React lui-même pour ses pistes de performance.
 */

type Fiber = {
  tag: number;
  type: unknown;
  flags: number;
  child: Fiber | null;
  sibling: Fiber | null;
  alternate: Fiber | null;
  return?: Fiber | null;
  actualDuration?: number;
};
type FiberRoot = { current: Fiber };

/** Composants fonction, classe, `forwardRef` et `memo` simple : ceux dont React chronomètre le rendu. */
const componentTags = new Set([0, 1, 11, 15]);
/** `PerformedWork` : le composant s’est rendu à cette validation (il n’a pas été sauté). */
const performedWork = 1;

type Named = { displayName?: string; name?: string; render?: Named };

export function componentName(fiber: Pick<Fiber, "tag" | "type">): string | undefined {
  const type = fiber.type as Named | undefined;
  if (!type) return undefined;
  const name =
    fiber.tag === 11
      ? type.displayName || type.render?.displayName || type.render?.name
      : type.displayName || type.name;
  // Les bibliothèques assemblées par Parcel (react-aria) préfixent leurs fonctions : `$76d0…$var$TableInner`.
  return name ? name.replace(/^\$[0-9a-f]+\$var\$/, "") || undefined : undefined;
}

/** Le composant le plus proche au-dessus d’une fibre. */
function parentComponentName(fiber: Fiber) {
  for (let parent = fiber.return; parent; parent = parent.return)
    if (componentTags.has(parent.tag)) return componentName(parent);
  return undefined;
}

/**
 * Parcourt les sous-arbres rendus d’une validation. Un composant interne qui porte le nom de son parent (le `Button`
 * de react-aria dans celui de socle-ui) est fondu dans son parent : il n’est compté qu’une fois.
 */
export function collectRenderedComponents(root: Fiber) {
  const components: Array<{ name: string; selfMs: number; mounted: boolean }> = [];
  const stack: Array<{ fiber: Fiber; parentName?: string }> = [];
  for (let child = root.child; child; child = child.sibling) stack.push({ fiber: child });
  while (stack.length) {
    const { fiber, parentName } = stack.pop() as { fiber: Fiber; parentName?: string };
    let name = parentName;
    if (componentTags.has(fiber.tag) && fiber.flags & performedWork) {
      const own = componentName(fiber);
      if (own && own !== parentName) {
        let selfMs = fiber.actualDuration ?? 0;
        for (let child = fiber.child; child; child = child.sibling) selfMs -= child.actualDuration ?? 0;
        components.push({ name: own, selfMs: Math.max(0, selfMs), mounted: fiber.alternate === null });
      }
      if (own) name = own;
    } else if (componentTags.has(fiber.tag)) {
      name = componentName(fiber) ?? parentName;
    }
    // Un sous-arbre que React n’a pas touché garde les mêmes enfants : on ne le parcourt pas.
    const touched =
      (fiber.actualDuration === undefined || fiber.actualDuration !== 0) &&
      (fiber.alternate === null || fiber.alternate.child !== fiber.child);
    if (!touched) continue;
    for (let child = fiber.child; child; child = child.sibling) stack.push({ fiber: child, parentName: name });
  }
  return components;
}

type Hook = {
  supportsFiber: boolean;
  renderers: Map<number, unknown>;
  inject: (renderer: unknown) => number;
  onCommitFiberRoot: (id: number, root: FiberRoot) => void;
  onCommitFiberUnmount: (id: number, fiber: Fiber) => void;
  onPostCommitFiberRoot: () => void;
  onScheduleFiberRoot: () => void;
  checkDCE: () => void;
};

function install() {
  const host = window as unknown as { __REACT_DEVTOOLS_GLOBAL_HOOK__?: Partial<Hook> };
  // Les vrais outils React, s’ils sont là, gardent la main : la page « Performance » le dira.
  if (host.__REACT_DEVTOOLS_GLOBAL_HOOK__) return;
  const renderers = new Map<number, unknown>();
  const hook: Hook = {
    supportsFiber: true,
    renderers,
    inject(renderer) {
      const id = renderers.size + 1;
      renderers.set(id, renderer);
      return id;
    },
    onCommitFiberRoot(_id, root) {
      try {
        const current = root.current;
        const components = collectRenderedComponents(current);
        if (!components.length) return;
        const timed = typeof current.actualDuration === "number";
        recordMonitorCommit({ durationMs: timed ? (current.actualDuration ?? 0) : 0, timed, components });
      } catch (cause) {
        // Une mesure ne doit jamais faire tomber le rendu.
        recordMonitorFailure("Rendus React", cause);
      }
    },
    onCommitFiberUnmount(_id, fiber) {
      try {
        if (!componentTags.has(fiber.tag)) return;
        const name = componentName(fiber);
        // Comme au montage, un composant interne du même nom que son parent est fondu dans celui-ci.
        if (name && name !== parentComponentName(fiber)) recordMonitorUnmount(name);
      } catch (cause) {
        recordMonitorFailure("Démontages React", cause);
      }
    },
    onPostCommitFiberRoot() {},
    onScheduleFiberRoot() {},
    checkDCE() {},
  };
  host.__REACT_DEVTOOLS_GLOBAL_HOOK__ = hook;
}

/** Fenêtre principale seulement : pas les fenêtres de page (`__ALFRED_PAGE_WINDOW__`) ni celle des agents. */
const mainWindow =
  typeof window !== "undefined" &&
  !(window as { __ALFRED_PAGE_WINDOW__?: unknown }).__ALFRED_PAGE_WINDOW__ &&
  !new URLSearchParams(window.location.search).has("window");
if (mainWindow && import.meta.env.MODE !== "test") {
  // En build de profilage, React écrirait une mesure `console.timeStamp` par composant rendu (pistes de performance) :
  // ce coût fausserait la mesure, comme en développement (`devReactOverhead`). `VITE_REACT_PERFORMANCE_TRACKS=1` les remet.
  if (import.meta.env.PROD && import.meta.env.VITE_REACT_PERFORMANCE_TRACKS !== "1")
    (console as { timeStamp?: unknown }).timeStamp = undefined;
  try {
    install();
  } catch (cause) {
    // Sans crochet, le moniteur montre les autres mesures.
    recordMonitorFailure("Crochet des outils React", cause);
  }
  // Au plus tôt, pour compter aussi les écouteurs posés au démarrage.
  try {
    startPerformanceMonitor();
  } catch (cause) {
    recordMonitorFailure("Démarrage du moniteur", cause);
  }
}
