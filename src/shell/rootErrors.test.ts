import { expect, it } from "vitest";
import { describeRootError } from "./rootErrors";

it("une erreur de rendu est journalisée avec la pile de ses composants", () => {
  const text = describeRootError("non rattrapée", new Error("Maximum update depth exceeded"), {
    componentStack: "\n    at item\n    at Tree\n    at Sidebar",
  });
  expect(text).toBe(
    "Erreur de rendu non rattrapée : Error: Maximum update depth exceeded\nComposants :\nat item\n    at Tree\n    at Sidebar",
  );
  expect(describeRootError("rattrapée", "x", { componentStack: undefined })).toBe(
    "Erreur de rendu rattrapée : x\nComposants : (pile non fournie)",
  );
});
