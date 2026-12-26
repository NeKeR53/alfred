import { sayError } from "./store";

/** Fait la commande ; un refus se dit dans la pastille. */
export const run = (command: Promise<unknown>) => void command.catch(sayError);
