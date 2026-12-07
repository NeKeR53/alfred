import { lazy, Suspense } from "react";
import { usePalette } from "../../features/palette/CommandPalette";

/** Le moniteur n’est ni chargé ni monté avant d’être ouvert depuis la palette (Ctrl+K). */
const PerformanceMonitor = lazy(() => import("./PerformanceView"));

export function PerformanceMonitorHost() {
  const open = usePalette((state) => state.monitor);
  const setMonitor = usePalette((state) => state.setMonitor);
  if (!open) return null;
  return (
    <Suspense fallback={null}>
      <PerformanceMonitor onClose={() => setMonitor(false)} />
    </Suspense>
  );
}
