import type { PillPlace } from "../../src/features/pill/api";

/** L’icône d’Alfred près de l’heure, sous Windows : la fenêtre de la pastille est à l’écran, le texte tient dans la barre. */
export const PLACE: PillPlace = {
  layout: "inline",
  side: "bottom",
  x: 900,
  y: 676,
  bar: 48,
  room: 600,
  width: 1000,
  visible: true,
};
