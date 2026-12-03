import { describe, expect, it } from "vitest";
import { clipPath, parseSlot, slotState } from "./agentSlots";

const frame = { x: 0, y: 0, width: 1000, height: 800 };
const rect = { x: 100, y: 50, width: 400, height: 500 };
const geometry = (patch: object = {}) => ({ rect, visible: rect, covered: [], ...patch });

describe("emplacement d’une conversation dans une page", () => {
  it("répond quand il est entier, assez grand et sans recouvrement", () => {
    expect(slotState("conversation", geometry(), frame)).toMatchObject({ interactive: true, hidden: false });
  });

  it("ne répond pas quand la page pose quelque chose dessus, même petit", () => {
    const covered = [{ x: 120, y: 480, width: 80, height: 30 }];
    expect(slotState("conversation", geometry({ covered }), frame)).toMatchObject({
      interactive: false,
      hidden: false,
    });
  });

  it("disparaît sous le voile d’une modale", () => {
    expect(slotState("conversation", geometry({ covered: [frame] }), frame).hidden).toBe(true);
  });

  it("ne répond pas si la page n’en montre qu’un morceau (le seul bouton « Autoriser »)", () => {
    const visible = { x: 100, y: 480, width: 400, height: 60 };
    expect(slotState("conversation", geometry({ visible }), frame).interactive).toBe(false);
  });

  it("ne répond pas s’il sort du cadre ou s’il est trop petit", () => {
    const outside = { ...rect, x: 800 };
    expect(slotState("conversation", geometry({ rect: outside, visible: outside }), frame).interactive).toBe(false);
    const small = { x: 0, y: 0, width: 200, height: 100 };
    expect(slotState("conversation", geometry({ rect: small, visible: small }), frame)).toMatchObject({
      interactive: false,
      large: false,
    });
  });

  it("découpe la vue autour d’un menu de la page", () => {
    expect(clipPath(rect, rect, [{ x: 110, y: 60, width: 20, height: 10 }])).toBe(
      'path(evenodd, "M0 0h400v500h-400ZM10 10h20v10h-20Z")',
    );
  });

  it("ignore un message mal formé", () => {
    expect(parseSlot(null)).toBeUndefined();
    expect(parseSlot({ slot: "../x", kind: "list", rect, visible: rect })).toBeUndefined();
    expect(parseSlot({ slot: "e1", kind: "autre", rect, visible: rect })).toBeUndefined();
    expect(parseSlot({ slot: "e1", kind: "list", rect: { x: "0" }, visible: rect })).toBeUndefined();
    expect(parseSlot({ slot: "e1", removed: true })).toEqual({ slot: "e1", removed: true });
  });
});
