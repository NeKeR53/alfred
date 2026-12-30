/** Contrat de `activity` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */
export const loadActivitySettings = () => import("./ActivitySettings");
export { automationActions, runAutomation } from "./actions";
export { openActivity, useActivityView } from "./open";
export { rhythmLabel } from "./track";
export { useActivityAttention } from "./useTracked";
