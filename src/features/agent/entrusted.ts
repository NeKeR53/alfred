/** Arrêter ce qu’une conversation a confié, pour le reste de l’interface. */
import { stopEntrusted as stopIn } from "./delegation";
import { useAgents } from "./store";

export const stopEntrusted = (coordinator: string) => stopIn(useAgents, coordinator);
