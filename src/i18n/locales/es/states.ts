import type { states as reference } from "../fr/states";

/** Libellés de la rubrique `states` en espagnol. Mêmes clés et arguments que `../fr/states.ts`. */
export const states: typeof reference = {
  seconds: (count: number) => `${count} s`,
  minutes: (count: number) => `${count} min`,
  hours: (count: number) => `${count} h`,
  days: (count: number) => `${count} ${count === 1 ? "día" : "días"}`,
  providerDefault: (duration: string) => `Valor por defecto del proveedor (${duration})`,
};
