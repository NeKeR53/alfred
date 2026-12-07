import { act, render, renderHook, screen, waitFor } from "@testing-library/react";
import { ActionBar, SocleProvider } from "socle-ui";
import { afterEach, describe, expect, it, vi } from "vitest";

vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
});

import { declareTopBarActions, refreshPage, useAsync } from "../sdk";
import { pressRefresh } from "../sdk/refreshKey";
import { bindRefreshShortcut, registerRefreshTarget } from "./refreshShortcut";

const stops: Array<() => void> = [];
afterEach(() => {
  for (const stop of stops.splice(0)) stop();
  document.body.innerHTML = "";
});

function press(init: KeyboardEventInit = {}) {
  const event = new KeyboardEvent("keydown", { key: "F5", code: "F5", bubbles: true, cancelable: true, ...init });
  document.body.dispatchEvent(event);
  return event;
}

function frame(shown = true) {
  const element = document.createElement("div");
  document.body.append(element);
  const refresh = vi.fn();
  stops.push(registerRefreshTarget({ element: () => element, shown: () => shown, refresh }));
  return { element, refresh };
}

describe("F5 dans la coquille", () => {
  it("empêche le rechargement et lance l’action « Actualiser » affichée, pas la page du dessous", () => {
    stops.push(bindRefreshShortcut());
    const { refresh } = frame();
    const onPress = vi.fn();
    render(
      <SocleProvider>
        <ActionBar zone="header" actions={[{ id: "r", label: "Actualiser", icon: <i />, shortcut: "F5", onPress }]} />
      </SocleProvider>,
    );
    expect(screen.getByRole("button").getAttribute("aria-keyshortcuts")).toBe("F5");
    expect(press().defaultPrevented).toBe(true);
    expect(onPress).toHaveBeenCalledTimes(1);
    expect(refresh).not.toHaveBeenCalled();
  });

  it("laisse le focus dans le champ où l’on écrit", () => {
    stops.push(bindRefreshShortcut());
    const onPress = vi.fn();
    render(
      <SocleProvider>
        <input aria-label="champ" />
        <ActionBar zone="header" actions={[{ id: "r", label: "Actualiser", icon: <i />, onPress }]} />
      </SocleProvider>,
    );
    screen.getByLabelText("champ").focus();
    press();
    expect(onPress).toHaveBeenCalledTimes(1);
    expect(document.activeElement).toBe(screen.getByLabelText("champ"));
  });

  it("sans action affichée, demande à la page affichée seulement, sans répétition", () => {
    stops.push(bindRefreshShortcut());
    const shown = frame();
    const hidden = frame(false);
    expect(press({ repeat: true }).defaultPrevented).toBe(true);
    expect(shown.refresh).not.toHaveBeenCalled();
    press();
    expect(shown.refresh).toHaveBeenCalledTimes(1);
    expect(hidden.refresh).not.toHaveBeenCalled();
  });

  it("ne touche ni à une page sous une modale, ni à Ctrl+F5, Maj+Ctrl+R et Cmd+R hors Mac, ni à une touche déjà traitée", () => {
    stops.push(bindRefreshShortcut());
    const { element, refresh } = frame();
    expect(press({ ctrlKey: true }).defaultPrevented).toBe(false);
    expect(press({ key: "r", metaKey: true }).defaultPrevented).toBe(false);
    expect(press({ key: "R", ctrlKey: true, shiftKey: true }).defaultPrevented).toBe(false);
    const take = (event: Event) => event.preventDefault();
    document.body.addEventListener("keydown", take);
    press();
    document.body.removeEventListener("keydown", take);
    element.setAttribute("aria-hidden", "true");
    press();
    expect(refresh).not.toHaveBeenCalled();
  });
});

describe("Mod+R et actions normées du socle (kind refresh, D-499)", () => {
  it("Ctrl+R hors Mac actualise comme F5, une seule fois", () => {
    stops.push(bindRefreshShortcut());
    const { refresh } = frame();
    expect(press({ key: "r", ctrlKey: true }).defaultPrevented).toBe(true);
    expect(refresh).toHaveBeenCalledTimes(1);
  });

  it("seule l’action de la page affichée part, pas celle d’une page gardée montée en arrière-plan", () => {
    stops.push(bindRefreshShortcut());
    const shown = vi.fn();
    const hidden = vi.fn();
    render(
      <SocleProvider>
        <div hidden>
          <ActionBar zone="header" actions={[{ id: "r", label: "Actualiser", kind: "refresh", onPress: hidden }]} />
        </div>
        <ActionBar zone="header" actions={[{ id: "r", label: "Actualiser", kind: "refresh", onPress: shown }]} />
      </SocleProvider>,
    );
    press();
    press({ key: "r", ctrlKey: true });
    expect(shown).toHaveBeenCalledTimes(2);
    expect(hidden).not.toHaveBeenCalled();
  });
});

describe("action « Actualiser » d’un document", () => {
  it("ignore une action désactivée, masquée, ou de ligne, et reconnaît « (F5) »", () => {
    const clicked = vi.fn();
    const add = (html: string) => {
      const box = document.createElement("div");
      box.innerHTML = html;
      box.addEventListener("click", clicked);
      document.body.append(box);
      return box;
    };
    add('<div hidden><button>Actualiser</button></div><div role="row"><button>Actualiser</button></div>');
    add("<button>Actualiser les modèles</button>");
    expect(pressRefresh(document)).toBe("none");
    add('<button aria-disabled="true">Actualiser</button>');
    expect(pressRefresh(document)).toBe("blocked");
    expect(clicked).not.toHaveBeenCalled();
    add('<button aria-label="Actualiser (F5)"></button>');
    expect(pressRefresh(document)).toBe("pressed");
    expect(clicked).toHaveBeenCalledTimes(1);
  });
});

describe("F5 dans une page de module", () => {
  it("sans action, relit les données suivies ; sinon lance l’action de la barre du haut", async () => {
    const load = vi.fn(async () => 1);
    const { result, unmount } = renderHook(() => useAsync(load, []));
    await waitFor(() => expect(result.current.data).toBe(1));
    act(() => refreshPage());
    await waitFor(() => expect(load).toHaveBeenCalledTimes(2));
    const activate = vi.fn();
    const declared = declareTopBarActions([{ id: "0:Actualiser", label: "Actualiser" }], activate);
    act(() => refreshPage());
    expect(activate).toHaveBeenCalledWith("0:Actualiser");
    expect(load).toHaveBeenCalledTimes(2);
    declared.dispose();
    unmount();
    expect(() => refreshPage()).not.toThrow();
    expect(load).toHaveBeenCalledTimes(2);
  });
});
