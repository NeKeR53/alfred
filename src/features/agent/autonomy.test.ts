import { expect, it } from "vitest";
import type { RosterAgent } from "../roster/store";
import { appliedAutonomy, chosenAutonomy } from "./autonomy";
import type { ConversationHeader } from "./model";

const card = (autonomy: string | null) => [{ id: "mails", builtIn: false, autonomy }] as unknown as RosterAgent[];
const thread = { id: "m", agent: "mails", autonomy: "ask" } as ConversationHeader;

it("la fiche dit le mode, le choix sous la saisie passe avant, Alfred reste sans fiche (AP-100)", () => {
  expect(appliedAutonomy(thread, card("auto"))).toBe("auto");
  expect(appliedAutonomy(thread, card(null))).toBe("ask");
  expect(appliedAutonomy({ ...thread, agent: undefined }, card("auto"))).toBe("ask");
  const chosen = { ...thread, ...chosenAutonomy(thread, "strict", card("auto")) };
  expect(appliedAutonomy(chosen, card("auto"))).toBe("strict");
  // Reprendre le mode de la fiche : un changement de la fiche vaut de nouveau ici.
  const back = { ...chosen, ...chosenAutonomy(chosen, "auto", card("auto")) };
  expect(appliedAutonomy(back, card("workspace"))).toBe("workspace");
});

it("un passage, un délégué et un module gardent leur mode", () => {
  for (const own of [{ origin: { reference: "automation:x", title: "x" } }, { parent: "a" }, { module: "notes" }])
    expect(appliedAutonomy({ ...thread, ...own }, card("auto"))).toBe("ask");
});
