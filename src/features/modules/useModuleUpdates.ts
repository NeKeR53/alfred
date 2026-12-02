import { useEffect } from "react";
import { isSecondaryWindow } from "../../shell/pageWindowMode";
import { countPendingUpdates, startModules, useModules } from "./store";

export { countPendingUpdates } from "./store";

/**
 * Nombre de mises à jour disponibles, hors modules figés et bloqués. Démarre la couche de données des modules : une
 * seule vérification réseau à l’ouverture puis toutes les 30 minutes, quel que soit le nombre d’utilisateurs.
 */
export function useModuleUpdates(): number {
  // Une fenêtre de page, ou celle des agents, ne montre pas les modules : elle ne relit rien et ne vérifie pas le réseau.
  useEffect(() => (isSecondaryWindow() ? undefined : startModules()), []);
  return useModules((state) => countPendingUpdates(state.updates));
}
