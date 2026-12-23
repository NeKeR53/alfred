import type { Turn, TurnItem } from "../model";

/** Une réunion montrée dans la conversation par `alfred meeting_show` : une carte vivante, pas une copie du texte. */
export interface MeetingCardRef {
  meeting: string;
  title: string;
  status?: string;
}

/** La sortie de la commande, quel que soit le harnais : ce JSON, seul ou imbriqué dans la sortie (échappé ou non). */
const FIELD = (name: string) => new RegExp(`\\\\*"${name}\\\\*"\\s*:\\s*\\\\*"((?:[^"\\\\]|\\\\+[^"\\\\])*)\\\\*"`);

function shown(item: TurnItem): MeetingCardRef | undefined {
  if (item.kind !== "activity" || item.status !== "completed") return undefined;
  const asked =
    /meeting_show\b/.test(item.title) || /\balfred(?:\.exe|\.cmd)?\s+meeting[_-]show\b/.test(item.detail ?? "");
  const content = item.content ?? "";
  const meeting = asked ? content.match(FIELD("meetingCard"))?.[1] : undefined;
  if (!meeting) return undefined;
  const status = content.match(FIELD("status"))?.[1];
  return { meeting, title: content.match(FIELD("title"))?.[1] ?? "", ...(status ? { status } : {}) };
}

/** Les réunions montrées dans un tour, chacune une fois, à la dernière demande. */
export function meetingCards(turn: Pick<Turn, "items">): MeetingCardRef[] {
  const cards = new Map<string, MeetingCardRef>();
  for (const item of turn.items) {
    const card = shown(item);
    if (card) cards.set(card.meeting, card);
  }
  return [...cards.values()];
}
