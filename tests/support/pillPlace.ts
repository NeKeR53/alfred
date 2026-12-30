import type { UserEvent } from "@testing-library/user-event";
import type {
  PillNotice,
  PillPlace,
  PillQuestion,
  PillReport,
  PillStack,
  PillView,
} from "../../src/features/pill/core";
import { noticeId } from "../../src/features/pill/notices";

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

let step = 0;
const at = () => ({ screenX: step, screenY: 0, clientX: step, clientY: 0 });
/** La souris vient d’ailleurs et se pose là : la pastille ne compte qu’un vrai déplacement (D-865 de socle-ui). */
export async function pointAt(user: UserEvent, target: Element): Promise<void> {
  step += 1;
  await user.pointer({ target: document.body, coords: at() });
  // jsdom ne donne pas le déplacement : elle avance encore d’un pas sur l’élément, comme une vraie souris.
  for (let i = 0; i < 2; i++) {
    step += 1;
    await user.pointer({ target, coords: at() });
  }
}
/** La souris est là sans bouger : le navigateur annonce quand même un survol. */
export async function restOn(user: UserEvent, target: Element): Promise<void> {
  await user.pointer({ target, coords: at() });
}

/** La pile ouverte sur sa première carte, comme le cœur la dit (AP-130). */
export const stacked = (cards: PillNotice[], stack: Partial<PillStack> = {}): Pick<PillView, "cards" | "stack"> => ({
  cards,
  stack: { ...(cards[0] ? { front: noticeId(cards[0]) } : {}), list: false, keys: false, ...stack },
});
/** Une question, dans la pile ouverte. */
export const asked = (question: PillQuestion): Pick<PillView, "question" | "cards" | "stack"> => ({
  question,
  ...stacked([{ card: "question", question }]),
});
/** Une nouvelle d’Alfred ; `patch` dit le reste. */
export const newsOf = (patch: Partial<Extract<PillNotice, { card: "news" }>> = {}): PillNotice => ({
  card: "news",
  ...reportOf(patch),
});
export const reportOf = (patch: Partial<PillReport> = {}): PillReport => ({
  id: "news:1",
  at: Date.now(),
  conversation: "c9",
  text: "",
  ...patch,
});
