/// <reference types="vite/client" />

/** Noms publics des composants de socle-ui, lus au build : le moniteur de performance sépare le socle d’Alfred. */
declare module "virtual:socle-component-names" {
  const names: string[];
  export default names;
}

interface ImportMetaEnv {
  /** Version d’Alfred (package.json), posée au build. */
  readonly VITE_ALFRED_VERSION?: string;
  /** "1" dans la build de diagnostic : React de profilage, qui chronomètre chaque composant. */
  readonly VITE_REACT_PROFILING?: string;
  readonly VITE_REACT_PERFORMANCE_TRACKS?: string;
}
