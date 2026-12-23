import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");

import { invoke } from "../../lib/native";
import type { ResolvedFunction } from "../../lib/types";
import { renderWithSocle } from "../modules/settingsHarness";
import { skeleton, TryDialog } from "./FunctionParts";

HTMLDialogElement.prototype.showModal = function () {
  this.open = true;
};
HTMLDialogElement.prototype.close = function () {
  this.open = false;
  this.dispatchEvent(new Event("close"));
};

const total: ResolvedFunction = {
  reference: "ventes/total",
  module: "ventes",
  id: "total",
  description: "Total des ventes d’une période.",
  input: {
    type: "object",
    properties: { mois: { type: "string", default: "2026-11" }, net: { type: "boolean" }, max: { type: "integer" } },
  },
  output: null,
  tool: false,
  missing: false,
  errors: [],
  uses: {},
  runtime: "ts",
};

let failure: string | undefined;

beforeEach(() => {
  failure = undefined;
  vi.mocked(invoke).mockReset();
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command !== "functions.call") throw new Error(`Commande inattendue : ${command}`);
    if (failure) throw new Error(failure);
    return { total: 1280 };
  });
});

it("tire un squelette d’entrée du schéma", () => {
  expect(skeleton({ type: "object", properties: { a: { type: "number" }, b: { enum: ["x", "y"] } } })).toEqual({
    a: 0,
    b: "x",
  });
  expect(skeleton(null)).toEqual({});
});

it("essaie une fonction : entrée préremplie, JSON invalide refusé, sortie ou erreur montrée", async () => {
  const user = userEvent.setup();
  const onClose = vi.fn();
  renderWithSocle(<TryDialog fn={total} onClose={onClose} />);
  const dialog = await screen.findByRole("dialog", { name: "Essayer « total »" });
  const input = within(dialog).getByLabelText(/^Entrée \(JSON\)/);
  expect(JSON.parse((input as HTMLTextAreaElement).value)).toEqual({ mois: "2026-11", net: false, max: 0 });
  await user.clear(input);
  await user.type(input, "{{ mois: ");
  await user.click(within(dialog).getByRole("button", { name: "Exécuter" }));
  expect(within(dialog).getByText(/Saisissez une entrée en JSON valide/)).toBeInTheDocument();
  expect(invoke).not.toHaveBeenCalled();

  await user.clear(input);
  await user.type(input, '{{ "mois": "2026-10" }');
  await user.click(within(dialog).getByRole("button", { name: "Exécuter" }));
  await waitFor(() => expect(dialog.querySelector("pre code")?.textContent).toContain('"total": 1280'));
  expect(invoke).toHaveBeenLastCalledWith("functions.call", { function: "ventes/total", input: { mois: "2026-10" } });

  failure = "Le client Jira a répondu 401.";
  await user.click(within(dialog).getByRole("button", { name: "Exécuter" }));
  expect(await within(dialog).findByText("Échec de l’exécution")).toBeInTheDocument();
  expect(dialog.querySelector("pre code")?.textContent).toContain("Le client Jira a répondu 401.");
  await user.click(within(dialog).getAllByRole("button", { name: "Fermer" }).at(-1) as HTMLElement);
  expect(onClose).toHaveBeenCalled();
});
