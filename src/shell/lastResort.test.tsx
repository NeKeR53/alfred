import { act, screen } from "@testing-library/react";
import { afterEach, expect, it, vi } from "vitest";
import { createWindowRoot } from "./lastResort";

vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
});

function Boom(): never {
  throw new Error("menu cassé");
}

afterEach(() => vi.restoreAllMocks());

it("une erreur que rien ne rattrape : la fenêtre le dit et propose de recharger, au lieu de rester vide", async () => {
  const logged = vi.spyOn(console, "error").mockImplementation(() => undefined);
  const element = document.body.appendChild(document.createElement("div"));
  const root = createWindowRoot(element);
  // Sans `act`, qui relancerait l’erreur ici.
  root.render(<Boom />);
  expect(await screen.findByText("La fenêtre n’a pas pu s’afficher")).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Recharger" })).toBeInTheDocument();
  expect(logged.mock.calls.flat().join(" ")).toContain("menu cassé");
  await act(async () => root.unmount());
  element.remove();
});
