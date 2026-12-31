import { render, waitFor } from "@testing-library/react";
import { useEffect } from "react";
import { expect, it, vi } from "vitest";
import { answerMockup, MOCKUP_MODULE } from "./mockups";

vi.mock("./PageFrame", () => ({
  PageFrame({ page, token }: { page: { reference: string }; token?: string }) {
    useEffect(() => {
      let dispose: () => void = () => undefined;
      void import("./snapshotTargets").then(({ registerSnapshotTarget }) => {
        const target = registerSnapshotTarget(
          page.reference,
          (message) => {
            const { id } = (message as { payload: { id: string } }).payload;
            setTimeout(() => target.receive({ id, image: { data: "iVBORw0KGgo=", width: 1280, height: 800 } }), 0);
          },
          true,
          undefined,
          false,
          token,
        );
        setTimeout(() => target.ready(), 0);
        dispose = () => target.dispose();
      });
      return () => dispose();
    }, [page.reference, token]);
    return <div data-testid={page.reference} />;
  },
}));

it("une maquette est dessinée hors de l’espace, puis son cadre disparaît", async () => {
  const { SnapshotFrames, screenshotMockup } = await import("./pageSnapshot");
  const { useShell } = await import("./store");
  const before = useShell.getState().snapshot;
  const view = render(<SnapshotFrames />);
  const shot = await screenshotMockup({ id: "m1", title: "Builds", panel: false });
  expect(shot).toMatchObject({ title: "Builds", width: 1280 });
  await waitFor(() => expect(view.queryByTestId(`${MOCKUP_MODULE}/m1`)).toBeNull());
  expect(useShell.getState().snapshot).toBe(before);
});

it("une maquette ne joint ni base, ni fonction, ni service", () => {
  for (const method of ["db.query", "functions.call", "clients.request", "states.watch", "ai.oneShot"])
    expect(() => answerMockup(method, () => null)).toThrow("Une maquette ne lit aucune donnée");
  expect(answerMockup("shell.notify", () => null)).toBeNull();
  expect(answerMockup("shell.context", () => "contexte")).toBe("contexte");
});
