/**
 * Analyse de l’affichage de la fenêtre, à la demande de la page « Performance » : ce qui coûte au moteur de rendu à
 * chaque image, et pèse plus sous Windows (WebView2, mise à l’échelle 125 et 150 %, carte graphique d’entreprise) que sur
 * un Mac. Rien n’y est une donnée métier : des comptes, des noms de polices et des noms de balises ou de classes.
 */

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
  const checks: RenderingCheck[] = [
    check(
      "elements",
      "Éléments du document",
      `${number.format(all.length)} (${number.format(hidden)} masqués)`,
      "Chaque élément affiché est restylé et remis en page quand son parent change. Les pages gardées en mémoire restent dans le document, masquées.",
      all.length > 15_000,
    ),
    check(
      "backdrop",
      "Flous d’arrière-plan (backdrop-filter)",
      number.format(counts.backdrop.count),
      "Le plus coûteux sous WebView2 : la zone derrière l’élément est relue et floutée à chaque image, et sans accélération graphique tout passe par le processeur.",
      counts.backdrop.count > 0,
      counts.backdrop.examples,
    ),
    check(
      "filter",
      "Filtres (filter)",
      number.format(counts.filter.count),
      "Flou, ombre portée ou opacité par filtre : un calque à part, redessiné quand son contenu change.",
      counts.filter.count > 20,
      counts.filter.examples,
    ),
    check(
      "shadow",
      "Ombres (box-shadow)",
      number.format(counts.shadow.count),
      "Une ombre floue est redessinée avec l’élément ; en grand nombre dans une liste qui défile, elle ralentit le défilement à 125 et 150 %.",
      counts.shadow.count > 50,
      counts.shadow.examples,
    ),
    check(
      "animations",
      "Animations en cours",
      `${number.format(running.length)} dont ${number.format(infinite.length)} sans fin`,
      "Une animation sans fin (indicateur d’attente, squelette) force une image à chaque rafraîchissement de l’écran, même invisible derrière une autre fenêtre.",
      infinite.length > 0,
      animationNames,
    ),
    check(
      "animated-elements",
      "Éléments animés par CSS",
      number.format(counts.animation.count),
      "Éléments qui portent une animation CSS, qu’elle tourne ou non.",
      counts.animation.count > 10,
      counts.animation.examples,
    ),
    check(
      "transitions",
      "Éléments avec transition",
      number.format(counts.transition.count),
      "Une transition sur une propriété de mise en page (largeur, hauteur, marge) remet la page en forme à chaque image pendant sa durée.",
      counts.transition.count > 300,
      counts.transition.examples,
    ),
    check(
      "will-change",
      "Calques forcés (will-change)",
      number.format(counts.willChange.count),
      "Chaque calque forcé occupe de la mémoire graphique ; trop de calques épuisent celle d’une carte intégrée.",
      counts.willChange.count > 30,
      counts.willChange.examples,
    ),
    check(
      "blend",
      "Modes de fusion (mix-blend-mode)",
      number.format(counts.blend.count),
      "La fusion relit ce qui est dessous à chaque image.",
      counts.blend.count > 0,
      counts.blend.examples,
    ),
    check(
      "fixed",
      "Éléments fixes ou collants",
      number.format(counts.fixed.count),
      "Recalculés à chaque défilement ; collants dans une liste longue, ils coûtent à chaque ligne.",
      counts.fixed.count > 40,
      counts.fixed.examples,
    ),
    check(
      "stylesheets",
      "Règles CSS",
      `${number.format(rules)} dans ${number.format(root.styleSheets.length)} feuilles${unreadable ? ` (${unreadable} illisibles)` : ""}`,
      "Chaque changement de classe confronte les éléments touchés à ces règles ; les sélecteurs larges (:has, *, attributs) coûtent le plus.",
      rules > 8_000,
    ),
    check(
      "fonts",
      "Polices",
      `${number.format(loadedFaces.length)} chargées sur ${number.format(faces.length)} déclarées`,
      `Familles : ${[...families].join(", ") || "aucune police web"}. Police du texte : ${bodyFont || "—"}. Une police absente de Windows est remplacée, et une police variable chargée tard redessine tout le texte.`,
      faces.length > 8,
    ),
    check(
      "display",
      "Écran",
      `${view.innerWidth} × ${view.innerHeight} px, échelle ${Math.round(view.devicePixelRatio * 100)} %`,
      "À 125 et 150 %, chaque image compte 1,6 à 2,3 fois plus de pixels qu’à 100 % : ombres, flous et dégradés coûtent d’autant.",
      view.devicePixelRatio > 1 && view.devicePixelRatio < 2,
    ),
    check(
      "gpu",
      "Carte graphique",
      gpu ?? "inconnue",
      "« SwiftShader », « Basic Render » ou « llvmpipe » : la vue web dessine sans carte graphique, chaque ombre et chaque défilement passe par le processeur.",
      /swiftshader|basic render|llvmpipe|software/i.test(gpu ?? ""),
    ),
    check(
      "preferences",
      "Préférences du système",
      [
        media("(prefers-reduced-motion: reduce)") ? "animations réduites" : "animations normales",
        media("(forced-colors: active)") ? "contraste élevé" : "couleurs normales",
        media("(prefers-color-scheme: dark)") ? "sombre" : "clair",
      ].join(", "),
      "Sous Windows, « Effets d’animation » désactivé donne des animations réduites.",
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
    recordMonitorFailure("Carte graphique", cause);
    return undefined;
  }
}
