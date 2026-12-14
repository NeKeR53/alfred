/**
 * Analyse de l’affichage de la fenêtre, à la demande de la page « Performance » : ce qui coûte au moteur de rendu à
 * chaque image, et pèse plus sous Windows (WebView2, mise à l’échelle 125 et 150 %, carte graphique d’entreprise) que sur
 * un Mac. Rien n’y est une donnée métier : des comptes, des noms de polices et des noms de balises ou de classes.
 */

import { messages } from "../../i18n";
import { localNumber } from "../../i18n/format";
import { recordMonitorFailure } from "./performanceMonitor";

/** Au-delà, l’analyse s’arrête : elle ne doit pas figer la fenêtre qu’elle mesure. */
const maxScannedElements = 25_000;

export type RenderingCheck = {
  id: string;
  label: string;
  value: string;
  /** Ce que ce chiffre veut dire, et pourquoi il pèse sous Windows. */
  note: string;
  /** Exemples d’éléments concernés : balise et première classe. */
  examples: string[];
  /** Vrai quand la valeur mérite qu’on s’y arrête. */
  warning: boolean;
};

export type RenderingAudit = { scannedAt: number; durationMs: number; checks: RenderingCheck[] };

const number = localNumber();

function describe(element: Element) {
  const className = typeof element.className === "string" ? element.className.trim().split(/\s+/)[0] : "";
  return className ? `${element.tagName.toLowerCase()}.${className}` : element.tagName.toLowerCase();
}

type Counter = { count: number; examples: Set<string> };
const counter = (): Counter => ({ count: 0, examples: new Set() });
function hit(target: Counter, element: Element) {
  target.count += 1;
  if (target.examples.size < 5) target.examples.add(describe(element));
}

const hasDuration = (value: string) => value.split(",").some((part) => Number.parseFloat(part) > 0);

/** Parcourt les styles calculés des éléments affichés et les animations en cours. */
export function auditRendering(root: Document = document): RenderingAudit {
  const start = performance.now();
  const view = root.defaultView ?? window;
  const all = root.getElementsByTagName("*");
  const counts = {
    filter: counter(),
    backdrop: counter(),
    shadow: counter(),
    willChange: counter(),
    transition: counter(),
    animation: counter(),
    blend: counter(),
    fixed: counter(),
  };
  let scanned = 0;
  let hidden = 0;
  for (const element of all) {
    if (scanned >= maxScannedElements) break;
    scanned += 1;
    const style = view.getComputedStyle(element);
    if (style.display === "none") {
      hidden += 1;
      continue;
    }
    if (style.filter && style.filter !== "none") hit(counts.filter, element);
    const backdrop =
      style.backdropFilter || (style as CSSStyleDeclaration & { webkitBackdropFilter?: string }).webkitBackdropFilter;
    if (backdrop && backdrop !== "none") hit(counts.backdrop, element);
    if (style.boxShadow && style.boxShadow !== "none") hit(counts.shadow, element);
    if (style.willChange && style.willChange !== "auto") hit(counts.willChange, element);
    if (hasDuration(style.transitionDuration)) hit(counts.transition, element);
    if (style.animationName && style.animationName !== "none") hit(counts.animation, element);
    if (style.mixBlendMode && style.mixBlendMode !== "normal") hit(counts.blend, element);
    if (style.position === "fixed" || style.position === "sticky") hit(counts.fixed, element);
  }

  const animations = typeof root.getAnimations === "function" ? root.getAnimations() : [];
  const running = animations.filter((animation) => animation.playState === "running");
  const infinite = running.filter((animation) => animation.effect?.getTiming().iterations === Number.POSITIVE_INFINITY);
  const animationNames = new Set(
    running.map((animation) =>
      animation instanceof CSSAnimation
        ? animation.animationName
        : animation instanceof CSSTransition
          ? `transition ${animation.transitionProperty}`
          : "animation script",
    ),
  );

  let rules = 0;
  let unreadable = 0;
  for (const sheet of root.styleSheets) {
    try {
      rules += sheet.cssRules.length;
    } catch {
      unreadable += 1;
    }
  }
  const faces = root.fonts ? [...root.fonts] : [];
  const loadedFaces = faces.filter((face) => face.status === "loaded");
  const families = new Set(faces.map((face) => face.family.replace(/["']/g, "")));
  const bodyFont = root.body ? view.getComputedStyle(root.body).fontFamily : "";
  const media = (query: string) => view.matchMedia?.(query).matches ?? false;

  const check = (
    id: string,
    label: string,
    value: string,
    note: string,
    warning: boolean,
    examples: Iterable<string> = [],
  ): RenderingCheck => ({ id, label, value, note, warning, examples: [...examples] });

  const gpu = graphicsRenderer();
  const t = messages().performance.checks;
  const checks: RenderingCheck[] = [
    check(
      "elements",
      t.elements,
      t.elementsValue(number.format(all.length), number.format(hidden)),
      t.elementsNote,
      all.length > 15_000,
    ),
    check(
      "backdrop",
      t.backdrop,
      number.format(counts.backdrop.count),
      t.backdropNote,
      counts.backdrop.count > 0,
      counts.backdrop.examples,
    ),
    check(
      "filter",
      t.filter,
      number.format(counts.filter.count),
      t.filterNote,
      counts.filter.count > 20,
      counts.filter.examples,
    ),
    check(
      "shadow",
      t.shadow,
      number.format(counts.shadow.count),
      t.shadowNote,
      counts.shadow.count > 50,
      counts.shadow.examples,
    ),
    check(
      "animations",
      t.animations,
      t.animationsValue(number.format(running.length), number.format(infinite.length)),
      t.animationsNote,
      infinite.length > 0,
      animationNames,
    ),
    check(
      "animated-elements",
      t.animatedElements,
      number.format(counts.animation.count),
      t.animatedElementsNote,
      counts.animation.count > 10,
      counts.animation.examples,
    ),
    check(
      "transitions",
      t.transitions,
      number.format(counts.transition.count),
      t.transitionsNote,
      counts.transition.count > 300,
      counts.transition.examples,
    ),
    check(
      "will-change",
      t.willChange,
      number.format(counts.willChange.count),
      t.willChangeNote,
      counts.willChange.count > 30,
      counts.willChange.examples,
    ),
    check(
      "blend",
      t.blend,
      number.format(counts.blend.count),
      t.blendNote,
      counts.blend.count > 0,
      counts.blend.examples,
    ),
    check(
      "fixed",
      t.fixed,
      number.format(counts.fixed.count),
      t.fixedNote,
      counts.fixed.count > 40,
      counts.fixed.examples,
    ),
    check(
      "stylesheets",
      t.stylesheets,
      t.stylesheetsValue(number.format(rules), number.format(root.styleSheets.length), unreadable),
      t.stylesheetsNote,
      rules > 8_000,
    ),
    check(
      "fonts",
      t.fonts,
      t.fontsValue(number.format(loadedFaces.length), number.format(faces.length)),
      t.fontsNote([...families].join(", ") || t.noWebFont, bodyFont || "—"),
      faces.length > 8,
    ),
    check(
      "display",
      t.display,
      t.displayValue(view.innerWidth, view.innerHeight, Math.round(view.devicePixelRatio * 100)),
      t.displayNote,
      view.devicePixelRatio > 1 && view.devicePixelRatio < 2,
    ),
    check("gpu", t.gpu, gpu ?? t.gpuUnknown, t.gpuNote, /swiftshader|basic render|llvmpipe|software/i.test(gpu ?? "")),
    check(
      "preferences",
      t.preferences,
      [
        media("(prefers-reduced-motion: reduce)") ? t.reducedMotion : t.normalMotion,
        media("(forced-colors: active)") ? t.highContrast : t.normalColors,
        media("(prefers-color-scheme: dark)") ? t.dark : t.light,
      ].join(", "),
      t.preferencesNote,
      false,
    ),
  ];
  return { scannedAt: Date.now(), durationMs: performance.now() - start, checks };
}

/** Carte graphique vue par la vue web : « SwiftShader » ou « Basic Render » veut dire rendu logiciel, sans GPU. */
export function graphicsRenderer() {
  try {
    const gl = document.createElement("canvas").getContext("webgl");
    const info = gl?.getExtension("WEBGL_debug_renderer_info");
    const renderer = info && gl ? String(gl.getParameter(info.UNMASKED_RENDERER_WEBGL)) : undefined;
    gl?.getExtension("WEBGL_lose_context")?.loseContext();
    return renderer;
  } catch (cause) {
    recordMonitorFailure("gpu", cause);
    return undefined;
  }
}
