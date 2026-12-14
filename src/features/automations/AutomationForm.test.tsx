import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");

import { invoke } from "../../lib/native";
import type { Snapshot } from "../../lib/types";
import { useShell } from "../../shell/store";
import { AutomationForm } from "./AutomationForm";
import type { AutomationItem } from "./api";

HTMLDialogElement.prototype.showModal = function () {
  this.open = true;
};
HTMLDialogElement.prototype.close = function () {
  this.open = false;
  this.dispatchEvent(new Event("close"));
};

const conversations = [
  {
    id: "c-1",
    title: "Rapport de novembre",
    autonomy: "workspace",
    origin: { reference: "meteo/carte", title: "Carte", agent: true, document: { id: "nov.md", title: "Novembre" } },
  },
  { id: "c-2", title: "Autre", autonomy: "workspace" },
];

const item = (action: AutomationItem["action"]): AutomationItem => ({
  id: "point",
  name: "Point",
  action,
  summary: "",
  trigger: { kind: "script" },
  enabled: true,
  status: "active",
  problem: null,
  createdBy: "user",
  running: false,
  lastRunAt: null,
  lastStatus: null,
  lastError: null,
  lastTrigger: null,
  lastConversation: null,
  nextRunAt: null,
  scriptFile: null,
  url: null,
});

beforeEach(() => {
  vi.mocked(invoke).mockReset();
  vi.mocked(invoke).mockImplementation(async (command: string) => {
    if (command === "conversations.list") return conversations;
    if (command === "automations.save") return { id: "point" };
    return null;
  });
  useShell.setState({
    snapshot: {
      path: "/espace",
      sections: [
        {
          pages: [
            { reference: "meteo/accueil", title: "Météo", agent: { instruction: "x" } },
            { reference: "meteo/notes", title: "Notes" },
          ],
        },
      ],
    } as unknown as Snapshot,
  });
});

it("garde l’agent d’une page, son document, et l’enregistre tel quel", async () => {
  render(
    <AutomationForm
      initial={item({
        kind: "agent",
        instruction: "Fais le point.",
        maxMinutes: 10,
        page: { reference: "meteo/carte", document: { id: "nov.md", title: "Novembre" } },
      })}
      functions={[]}
      maxMinutes={120}
      onClose={() => undefined}
    />,
  );
  expect(screen.getByRole("radio", { name: /L’agent d’une page/ })).toBeChecked();
  // La page qui place ses conversations est connue par sa conversation ; son document aussi.
  expect(await screen.findAllByText("Carte")).not.toHaveLength(0);
  expect(await screen.findAllByText("Novembre")).not.toHaveLength(0);
  await userEvent.click(screen.getByRole("button", { name: "Enregistrer" }));
  expect(vi.mocked(invoke)).toHaveBeenCalledWith(
    "automations.save",
    expect.objectContaining({
      action: {
        kind: "agent",
        instruction: "Fais le point.",
        maxMinutes: 10,
        page: { reference: "meteo/carte", document: { id: "nov.md", title: "Novembre" } },
      },
    }),
  );
});

it("garde l’agent d’Alfred quand l’action ne vise pas de page", async () => {
  render(
    <AutomationForm
      initial={item({ kind: "agent", instruction: "Relance.", maxMinutes: 5 })}
      functions={[]}
      maxMinutes={120}
      onClose={() => undefined}
    />,
  );
  expect(screen.getByRole("radio", { name: /L’agent d’Alfred/ })).toBeChecked();
  expect(screen.queryByText("Page")).toBeNull();
});
