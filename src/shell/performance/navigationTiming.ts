import { useEffect } from "react";
import { recordMonitorEvent, setMonitorView } from "./performanceMonitor";

/**
 * Temps de clic du menu : de la dernière action de l’utilisateur (appui, touche) à l’image qui montre la vue choisie,
 * inscrit au moniteur de performance (« Clic du menu → page affichée »). Un seul écouteur capturé par type, passif.
 */
let lastInput = 0;
let installed = false;
function install() {
  if (installed || typeof document === "undefined") return;
  installed = true;
  const mark = () => {
    lastInput = performance.now();
  };
  document.addEventListener("pointerdown", mark, { capture: true, passive: true });
  document.addEventListener("keydown", mark, { capture: true, passive: true });
}

/** Une action plus ancienne n’a pas causé ce changement de vue (relecture, ouverture par le cœur). */
const INPUT_WINDOW_MS = 1_000;

/** À appeler par la coquille avec la clé de la vue affichée (`agent`, `section:<id>`, `modules`…). */
export function useViewTiming(view: string) {
  useEffect(() => {
    install();
    setMonitorView(view);
    const started = lastInput;
    if (!started || performance.now() - started > INPUT_WINDOW_MS) return;
    let second = 0;
    const first = requestAnimationFrame(() => {
      second = requestAnimationFrame(() => recordMonitorEvent("navigation", performance.now() - started, view));
    });
    return () => {
      cancelAnimationFrame(first);
      cancelAnimationFrame(second);
    };
  }, [view]);
}
