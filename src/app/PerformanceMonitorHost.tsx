import { lazy, Suspense } from "react";
import { usePalette } from "../features/palette/store";

/** Le moniteur n’est ni chargé ni monté avant d’être ouvert depuis la palette (Ctrl+K). */
const PerformanceMonitor = lazy(() => import("../shell/performance/PerformanceView"));

/**
 * Le moniteur, ou rien tant qu’il est fermé. Une fonction appelée par `App`, pas un composant : un composant hôte vide
 * serait monté sur chaque page (budgets de rendu).
 */
export function usePerformanceMonitor() {
  const open = usePalette((state) => state.monitor);
  const setMonitor = usePalette((state) => state.setMonitor);
  if (!open) return null;
  return (
    <Suspense fallback={null}>
      <PerformanceMonitor onClose={() => setMonitor(false)} />
    </Suspense>
  );
}
