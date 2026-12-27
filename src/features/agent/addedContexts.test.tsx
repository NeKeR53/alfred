/** Ce qu’Alfred joint à un message tient dans un petit « i » ; un texte collé reste visible (AP-154). */
import { fireEvent, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";

vi.mock("../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/native")>()),
  invoke: vi.fn(async () => []),
  onNativeEvent: vi.fn(() => () => {}),
}));

import { type Conversation, type ConversationRuntime, outgoingText, type UserMessage } from "./model";
import { render } from "./socle.test-helper";
import { Transcript } from "./Transcript";

const idle: ConversationRuntime = { status: "idle", approvals: [], questions: [], queued: [] };

const thread = (user: UserMessage): Conversation => ({
  id: "fil",
  title: "Alfred",
  provider: "claude",
  cwd: "/espace",
  autonomy: "ask",
  createdAt: 0,
  updatedAt: 0,
  archived: false,
  unread: false,
  started: true,
  thread: true,
  turns: [{ id: "t1", user, items: [], status: "done", startedAt: 1_000, endedAt: 2_000 }],
});

const message = (contexts: UserMessage["contexts"]): UserMessage => ({
  text: "Ouvre T3 Code",
  attachments: [],
  contexts,
});
const show = (user: UserMessage) => render(<Transcript conversation={thread(user)} runtime={idle} />);
const info = () => screen.queryAllByRole("button", { name: "Contexte ajouté au message" });
const card = (name: string) => screen.queryByRole("button", { name: new RegExp(`^Voir ${name} ·`) });

const added = [
  { id: "a", title: "Pastille", text: "La demande vient de la pastille." },
  { id: "b", title: "Demande vocale", text: "Réponds à voix haute." },
  { id: "c", title: "Aiguilleur", text: "Choix : T3 Code." },
];
const paste = { id: "p", title: "Texte collé 1", text: "Une longue liste." };

describe("contextes joints à un message (AP-154)", () => {
  it("trois ajouts d’Alfred : un seul « i », aucune carte ; le volet les donne tous", async () => {
    show(message(added));
    expect(info()).toHaveLength(1);
    for (const context of added) expect(card(context.title)).toBeNull();
    fireEvent.click(info()[0] as HTMLElement);
    const panel = await waitFor(() => screen.getByRole("dialog", { name: "Contexte ajouté au message" }));
    for (const context of added) {
      expect(panel.textContent).toContain(context.title);
      expect(panel.textContent).toContain(context.text);
    }
  });

  it("un texte collé reste une carte, seul ou avec les ajouts", () => {
    const alone = show(message([paste]));
    expect(card("Texte collé 1")).toBeTruthy();
    expect(info()).toHaveLength(0);
    alone.unmount();
    show(message([paste, ...added]));
    expect(card("Texte collé 1")).toBeTruthy();
    expect(card("Pastille")).toBeNull();
    expect(info()).toHaveLength(1);
  });

  it("un collage nommé dans une autre langue reste une carte", () => {
    show(message([{ ...paste, title: "Pasted text 1" }]));
    expect(card("Pasted text 1")).toBeTruthy();
    expect(info()).toHaveLength(0);
  });

  it("un contexte caché reste caché, et un message sans contexte n’a pas de « i »", () => {
    const hidden = show(message([{ id: "h", title: "Secret", text: "pour l’agent", hidden: true }]));
    expect(info()).toHaveLength(0);
    expect(card("Secret")).toBeNull();
    hidden.unmount();
    show(message([]));
    expect(info()).toHaveLength(0);
  });

  it("l’agent reçoit le même texte : l’affichage ne retire rien au message", () => {
    const user = message([...added, paste]);
    const before = outgoingText(user);
    show(user);
    expect(outgoingText(user)).toBe(before);
    for (const context of user.contexts) expect(before).toContain(context.text);
  });
});
