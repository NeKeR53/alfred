/** Contrat de `navigation` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */
export const loadNavigationSettings = () => import("./NavigationSettings");

export { applyLayoutChange } from "./navigationEditing";
