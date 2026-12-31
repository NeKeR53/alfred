/**
 * Ce que la coquille demande sans savoir qui le tient : une fonctionnalité s’inscrit ici depuis l’assemblage
 * (`src/app/register.ts`), et la coquille ne cite aucune fonctionnalité (docs/domaines.md, « L’interface »).
 */
import type { Uses } from "../lib/types";

/** Montre une valeur scellée ; rend vrai si l’utilisateur l’a affichée ou copiée. */
export type Reveal = (request: {
  subject: { kind: string; module: string; reference: string };
  ref: string;
  label?: string;
  /** Qui demande, en clair. */
  from: string;
}) => Promise<boolean>;

/** Compteur qui recharge une page quand un service dont elle dépend devient prêt. C’est un crochet. */
export type UsePageReloads = (module: string, uses: Uses | undefined, enabled: boolean) => number;

export const slots: {
  reveal: Reveal;
  usePageReloads: UsePageReloads;
  /** Vrai si le module vient d’un marketplace. Un module encore inconnu vient d’être créé ici : faux. */
  fromMarketplace: (module: string) => boolean;
} = {
  reveal: () => Promise.resolve(false),
  usePageReloads: () => 0,
  fromMarketplace: () => false,
};
