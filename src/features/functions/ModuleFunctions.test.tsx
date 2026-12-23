import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native", () => ({
  invoke: vi.fn(),
  onNativeEvent: vi.fn(() => () => undefined),
}));
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
});

import { invoke } from "../../lib/native";
import type { ModuleSummary, ResolvedFunction } from "../../lib/types";
import { useShell } from "../../shell/store";
import { renderWithSocle } from "../modules/settingsHarness";
import { VerifyDialog } from "./ModuleFunctions";

HTMLDialogElement.prototype.showModal = function () {
  this.open = true;
};
HTMLDialogElement.prototype.close = function () {
  this.open = false;
  this.dispatchEvent(new Event("close"));
};

const fn = (id: string, patch: Partial<ResolvedFunction>): ResolvedFunction => ({
  reference: `jira/${id}`,
  module: "jira",
  id,
  description: "",
  input: null,
  output: null,
  tool: false,
  missing: false,
  errors: [],
  uses: {},
  runtime: "ts",
  ...patch,
});

const jira: ModuleSummary = {
  id: "jira",
  name: "Jira",
  version: "1.0.0",
  description: "",
  readOnly: false,
  origin: null,
  hidden: false,
  requires: [],
  requiredBy: ["sprint"],
  pages: 0,
  functions: 3,
  clients: [{ id: "jira", label: "Jira" }],
  webhooks: [],
  schedules: [],
};

let runs: Array<Record<string, unknown>>;

beforeEach(() => {
  runs = [];
  useShell.setState({
    snapshot: {
      path: "/tmp/espace",
      name: "Atelier",
      accent: null,
      sections: [],
      settingsPages: [],
      modules: [jira],
      functions: [
        fn("lister", { effect: "read", tests: [{ name: "Tickets ouverts", input: {} }] }),
        fn("lire", { effect: "read", tests: [{ name: "Un ticket", input: {} }] }),
        fn("commenter", {
          effect: "write",
          tests: [{ name: "Commente", input: {}, target: { field: "issue", label: "Ticket de test" } }],
        }),
      ],
      bindings: {},
      problems: [],
    },
  });
  vi.mocked(invoke).mockImplementation((async (command: string, args: Record<string, unknown> = {}) => {
    switch (command) {
      case "functions.runTest":
        runs.push(args);
        if (args.function === "jira/lire")
          return { status: "failed", message: "« key » est absent.", output: '{\n  "id": 1\n}' };
        return { status: "passed", message: "Sortie conforme.", output: "{}" };
      default:
        throw new Error(`Commande inattendue : ${command}`);
    }
  }) as typeof invoke);
});

it("vérifie les lectures d’office, l’une après l’autre, et les écritures avec leur cible et l’accord", async () => {
  const user = userEvent.setup();
  const functions = useShell.getState().snapshot?.functions ?? [];
  renderWithSocle(<VerifyDialog module={jira} functions={functions} onClose={() => {}} />);
  const dialog = await screen.findByRole("dialog");
  // Une consigne en tête : ce qui est testé, et ce qu’il reste à faire pour les écritures.
  expect(within(dialog).getByText(/Alfred lance les 3 tests déclarés.*indiquez une cible de test/)).toBeInTheDocument();
  expect(within(dialog).getByRole("progressbar", { name: "Avancement" })).toBeInTheDocument();
  // Les deux lectures partent seules, l’une après l’autre ; l’écriture attend.
  await waitFor(() => expect(runs).toHaveLength(2));
  expect(runs.map((run) => [run.function, run.approved])).toEqual([
    ["jira/lister", false],
    ["jira/lire", false],
  ]);
  await within(dialog).findByText(/« key » est absent\./);
  expect(within(dialog).getByText("Réussi")).toBeInTheDocument();
  expect(within(dialog).getAllByText("Sortie reçue").length).toBeGreaterThan(0);

  const launch = within(dialog).getByRole("button", { name: "Lancer les écritures" });
  expect(launch).toBeDisabled();
  await user.type(within(dialog).getByRole("textbox", { name: "Ticket de test pour « Commente »" }), "TEST-1");
  await user.click(launch);
  await user.click(within(await screen.findByRole("alertdialog")).getByRole("button", { name: "Lancer" }));
  await waitFor(() => expect(runs).toHaveLength(3));
  expect(runs[2]).toEqual({ function: "jira/commenter", test: "Commente", approved: true, target: "TEST-1" });
});
