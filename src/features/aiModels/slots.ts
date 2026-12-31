/** Ce que les capacités d’IA demandent à la voix, sans la citer : `src/app/register.ts` le remplit. */
export const slots: {
  /** Fait parler Alfred avec Kokoro, depuis ces fichiers ; les autres réglages de la voix restent. */
  chooseKokoro: (files: { python: string; model: string; voices: string }) => Promise<unknown>;
} = {
  chooseKokoro: () => Promise.reject(new Error("Prise des capacités d’IA non remplie (app/register.ts).")),
};
