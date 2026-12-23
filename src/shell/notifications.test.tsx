/** Notifications d’Alfred portées par socle-ui : temps (D-820), répétitions (D-821), actions gardées (D-822). */
import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { NotificationCenter } from "socle-ui";
import { beforeEach, expect, it, vi } from "vitest";
import { notify, useNotifications } from "./notifications";
import { notifications } from "./socle";

beforeEach(() => useNotifications.getState().clear());

const shown = () => notifications.toastQueue.visibleToasts;
const timeOf = (title: string) => shown().find((toast) => toast.content.title === title)?.timeout;

it("laisse socle-ui choisir le temps : 5 s, 8 s avec un bouton ou une alerte, 12 s pour une erreur", () => {
  notify({ title: "Fait", tone: "success" });
  notify({ title: "Archivée", tone: "success", action: { label: "Annuler", run: () => undefined } });
  notify({ title: "Expire demain", tone: "warning" });
  expect([timeOf("Fait"), timeOf("Archivée"), timeOf("Expire demain")]).toEqual([5_000, 8_000, 8_000]);
  notify({ title: "Non envoyée", tone: "error" });
  notify({ title: "Attend une réponse", tone: "warning", persistent: true });
  expect(timeOf("Non envoyée")).toBe(12_000);
  expect(shown().map((toast) => toast.content.title)).toContain("Attend une réponse");
  expect(timeOf("Attend une réponse")).toBeUndefined();
});

it("compte une erreur répétée sur une seule carte et une seule ligne", async () => {
  render(<NotificationCenter />);
  act(() => {
    notify({ title: "Partage en échec", description: "Le serveur ne répond pas.", tone: "error" });
    notify({ title: "Partage en échec", description: "Le serveur ne répond pas.", tone: "error" });
  });
  expect(useNotifications.getState().items).toHaveLength(1);
  expect(shown()).toHaveLength(1);
  fireEvent.click(screen.getByRole("button", { name: /^Notifications/ }));
  const panel = await screen.findByRole("dialog", { name: "Notifications" });
  expect(within(panel).getAllByText("Le serveur ne répond pas.")).toHaveLength(1);
  expect(within(panel).getByText("2 fois")).toBeInTheDocument();
});

it("garde séparées deux erreurs de même texte qui réparent deux choses", () => {
  const first = vi.fn();
  const second = vi.fn();
  notify({ title: "Envoi refusé", tone: "error", action: { label: "Réessayer", run: first } });
  notify({ title: "Envoi refusé", tone: "error", action: { label: "Réessayer", run: second } });
  expect(useNotifications.getState().items).toHaveLength(2);
  expect(shown()).toHaveLength(2);
});

it("garde les deux boutons dans la cloche quand la surimpression est partie ; chacun ne sert qu’une fois", async () => {
  const journal = vi.fn();
  const again = vi.fn();
  render(<NotificationCenter />);
  act(() => {
    const id = notify({
      title: "Build #42 en échec",
      tone: "error",
      actions: [
        { label: "Journal", run: journal },
        { label: "Relancer", run: again },
      ],
    });
    useNotifications.getState().dismissToast(id);
  });
  expect(shown()).toHaveLength(0);
  const bell = screen.getByRole("button", { name: /^Notifications/ });
  fireEvent.click(bell);
  const panel = await screen.findByRole("dialog", { name: "Notifications" });
  expect(within(panel).getByRole("button", { name: "Journal" })).toBeInTheDocument();
  fireEvent.click(within(panel).getByRole("button", { name: "Relancer" }));
  expect(again).toHaveBeenCalledTimes(1);
  expect(journal).not.toHaveBeenCalled();

  fireEvent.click(bell);
  const reopened = await screen.findByRole("dialog", { name: "Notifications" });
  expect(within(reopened).getByRole("button", { name: "Journal" })).toBeInTheDocument();
  expect(within(reopened).queryByRole("button", { name: "Relancer" })).toBeNull();
});

it("`quiet` : une ligne dans la cloche, sans surimpression", () => {
  notify({ title: "Déjà dit par la pastille", quiet: true });
  expect(shown()).toHaveLength(0);
  expect(notifications.getItems()).toHaveLength(1);
  expect(useNotifications.getState()).toMatchObject({ toasts: [], items: [{ title: "Déjà dit par la pastille" }] });
});
