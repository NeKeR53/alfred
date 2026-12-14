import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { expect, it, vi } from "vitest";
import type { Snapshot } from "../../lib/types";
import { useShell } from "../../shell/store";
import { PlacementCard } from "./PlacementCard";
import { render } from "./socle.test-helper";

it("garde l’usage du panneau proposé par l’agent", async () => {
  useShell.setState({
    snapshot: {
      path: "/espace",
      name: "Espace",
      sections: [{ id: "deck/principal", label: "Présentations", pages: [{ reference: "deck/deck", title: "Deck" }] }],
      settingsPages: [],
    } as unknown as Snapshot,
  });
  const onSubmit = vi.fn();
  const user = userEvent.setup();
  render(
    <PlacementCard
      payload={{ title: "Assistant", suggestion: { kind: "panel", page: "deck/deck", role: "assistant" } }}
      onSubmit={onSubmit}
      onCancel={() => undefined}
    />,
  );
  await user.click(screen.getByRole("button", { name: "Placer la page" }));
  expect(onSubmit).toHaveBeenLastCalledWith({
    title: "Assistant",
    target: { kind: "panel", page: "deck/deck", role: "assistant" },
  });
});
