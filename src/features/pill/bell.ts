/**
 * La cloche d’Alfred et la pile de la pastille sont la même chose, vue de deux endroits (AP-130) : un seul nombre, celui
 * du cœur (`awaiting`). Lire ou retirer d’un côté le fait de l’autre.
 *
 * - Une nouvelle a déjà sa ligne (`pill:told`) ; une question reçoit la sienne ici, et « Voir » l’ouvre dans la pile.
 * - Ouvrir la cloche lit les nouvelles simples. Un contenu, une panne ou une question attend encore son geste.
 * - Une ligne qui n’attend rien part d’elle-même après la durée réglée (AP-176).
 * - Retirer une ligne ferme sa carte ; « Tout effacer » vaut « Tout fermer », qui s’annule dans la pastille.
 *
 * Chemin de chargement : la cloche s’affiche sans attendre, avec ses lignes. Le nombre arrive avec l’état de la pastille,
 * lu une seule fois pour toute la fenêtre (`pillViewStore`), une fois l’espace connu ; ensuite, chaque événement le donne
 * tout de suite. Une lecture en panne garde le dernier connu.
 */
import { messages } from "../../i18n";
import { useAppearanceStore } from "../../shell/appearance";
import { notify, useNotifications } from "../../shell/notifications";
import { notifications } from "../../shell/socle";
import { useShell } from "../../shell/store";
import { closeAllCards, discardCard, onPillLag, onPillState, type PillView, readNews, revealQuestion } from "./api";
import { noticeId } from "./notices";
import { pillViewStore } from "./waiting";

const quietly = (command: Promise<unknown>, what: string) =>
  void command.catch((error: unknown) => console.warn(`${what} :`, error));

/** Suit la vue de la pastille ; un événement arrivé pendant la première lecture est plus récent. */
function follow(apply: (view: PillView) => void) {
  let fresh = false;
  // Un événement sans vue dit seulement qu’elle a changé : la lecture qui suit la donne.
  onPillState((view: PillView | null) => {
    fresh = Boolean(view);
    if (view) apply(view);
  });
  onPillLag(() => {
    fresh = false;
  });
  pillViewStore.useStore.subscribe(({ data }, { data: before }) => {
    if (data && data !== before && !fresh) apply(data);
  });
  readOnce();
}

let reads = false;

/** Lue une fois l’espace connu : une lecture d’avant serait aussitôt refaite. */
function readOnce() {
  if (reads) return;
  if (useShell.getState().snapshot?.path) {
    reads = true;
    pillViewStore.retain();
    return;
  }
  const stop = useShell.subscribe(({ snapshot }) => {
    if (!snapshot?.path) return;
    stop();
    readOnce();
  });
}

let counted = false;

/** À appeler une fois par fenêtre. */
export function bindBellCount() {
  if (counted) return;
  counted = true;
  follow((view) => notifications.setWaiting(view.awaiting ?? null));
}

/** Ce que la dernière vue de la pastille dit attendre l’utilisateur. */
let waitingCards: ReadonlySet<string> = new Set();
let leaving: ReturnType<typeof setTimeout> | undefined;

/** Un délai plus long que 24 jours déborde dans un navigateur : la suite se revoit au réveil. */
const LONGEST_WAIT = 24 * 60 * 60_000;

/**
 * Une ligne qui n’attend rien quitte la cloche après la durée réglée, comme sa carte (AP-176). Une question, une panne
 * ou un message qui attend une réponse reste. Un seul réveil, à l’heure de la prochaine.
 */
function leaveOnTime() {
  clearTimeout(leaving);
  const keep = useAppearanceStore.getState().keepMinutes * 60_000;
  const known = new Map(useNotifications.getState().items.map((item) => [item.socleId, item]));
  const plain = notifications.getItems().filter(({ id }) => {
    const item = known.get(id);
    return !item?.persistent && !(item?.card && waitingCards.has(item.card));
  });
  const now = Date.now();
  const old = plain.filter(({ at }) => now - at >= keep);
  if (old.length > 0) {
    isTold = true;
    try {
      useNotifications.getState().forget(old.map(({ id }) => id));
    } finally {
      isTold = false;
    }
  }
  const next = plain.reduce(
    (soonest, { at }) => (now - at < keep ? Math.min(soonest, at + keep - now) : soonest),
    Infinity,
  );
  leaving = next === Infinity ? undefined : setTimeout(leaveOnTime, Math.min(next, LONGEST_WAIT));
}

/** Les cartes que le cœur vient de nous dire lues : la cloche n’a pas à les lui redire. */
let isTold = false;

/** Lues ou fermées dans la pastille : leurs lignes le sont aussi. */
export function readInPill(cards: readonly string[]) {
  isTold = true;
  try {
    useNotifications.getState().markCardsRead(cards);
  } finally {
    isTold = false;
  }
}

function syncQuestions({ cards = [] }: PillView) {
  const { items } = useNotifications.getState();
  const known = new Set(items.map((item) => item.card));
  // Une carte d’accord a déjà sa ligne, écrite par sa conversation.
  const asked = cards.flatMap((notice) =>
    notice.card === "question" && !notice.question.approval ? [notice.question] : [],
  );
  // La plus ancienne d’abord : la plus récente finit en haut.
  for (const question of asked.filter(({ id }) => !known.has(id)).reverse())
    notify({
      title: question.question,
      source: question.agent,
      quiet: true,
      card: question.id,
      action: {
        label: messages().pill.approval.see,
        run: () => quietly(revealQuestion(question.id), "Question non montrée"),
      },
    });
  const waiting = new Set(cards.map(noticeId));
  // La ligne d’un contenu porte le numéro du contenu ; celle d’une autre nouvelle, le sien.
  waitingCards = new Set(
    cards.flatMap((notice) => {
      if (notice.card === "question") return [notice.question.id];
      const needsHim = notice.failed || notice.asks || notice.suite;
      return needsHim && !notice.seen ? [notice.id, ...(notice.content ? [notice.content] : [])] : [];
    }),
  );
  leaveOnTime();
  const gone = items.filter((item) => !item.read && item.card && isQuestion(item.card) && !waiting.has(item.card));
  if (gone.length > 0) readInPill(gone.flatMap(({ card }) => card ?? []));
}

const isQuestion = (card: string) => !card.startsWith("news:") && !card.startsWith("content:");

let bound = false;

/** À appeler une fois, dans la fenêtre principale : ses lignes et les cartes vont ensemble. */
export function bindBell() {
  if (bound) return;
  bound = true;
  follow(syncQuestions);
  useAppearanceStore.subscribe(({ keepMinutes }, { keepMinutes: last }) => {
    if (keepMinutes !== last) leaveOnTime();
  });
  let before = notifications.getItems();
  notifications.subscribe(() => {
    const now = notifications.getItems();
    const last = before;
    before = now;
    if (now === last || isTold) return;
    leaveOnTime();
    const lines = new Map(useNotifications.getState().items.map((item) => [item.socleId, item]));
    const cardOf = (id: string) => lines.get(id)?.card;
    // Au-delà de cent, la plus ancienne ligne tombe d’elle-même : personne ne l’a retirée.
    const kept = new Set(now.map(({ id }) => id));
    const removed = now.length < last.length ? last.filter(({ id }) => !kept.has(id)) : [];
    const closed = removed.flatMap(({ id }) => cardOf(id) ?? []);
    if (closed.length > 1 && now.length === 0) quietly(closeAllCards(), "Notifications non fermées");
    // Retirer est sa décision ; lire ne fait rien perdre (AP-167).
    else for (const card of closed) quietly(discardCard(card), "Notification non fermée");
    const wasRead = new Set(last.flatMap(({ id, read }) => (read ? [id] : [])));
    const seen = now.filter(({ id, read }) => read && !wasRead.has(id) && lines.get(id)?.isPlain);
    const plain = seen.flatMap(({ id }) => cardOf(id) ?? []);
    if (plain.length > 0) quietly(readNews(plain), "Nouvelles non lues dans la pastille");
  });
}
