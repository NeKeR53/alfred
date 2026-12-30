/** Contrat de `access` : tout ce que le reste de l’interface peut citer (docs/domaines.md, « L’interface »). */
export const loadAccessSettings = () => import("./AccessSettings");
export { useAccesses } from "./accesses";
