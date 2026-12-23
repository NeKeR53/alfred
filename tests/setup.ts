import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import { afterEach, beforeEach, vi } from "vitest";

// Le dernier espace connu (src/shell/store.ts) ne passe pas d’un test à l’autre.
afterEach(() => {
  if (typeof localStorage !== "undefined") localStorage.removeItem("alfred.start");
});

// jsdom n’a ni `ResizeObserver` ni `matchMedia` : les composants de socle-ui (AppShell, Table, SettingsPage…) les
// lisent pour leur mise en page. Ces versions vides suffisent aux tests, qui ne mesurent rien.
class EmptyResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}
globalThis.ResizeObserver ??= EmptyResizeObserver as unknown as typeof ResizeObserver;
if (typeof window !== "undefined") {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    onchange: null,
    addListener: () => {},
    removeListener: () => {},
    addEventListener: () => {},
    removeEventListener: () => {},
    dispatchEvent: () => false,
  })) as unknown as typeof window.matchMedia;
  Element.prototype.scrollIntoView ??= () => {};
  // La carte du SegmentedControl glisse (socle-ui 1.36.4).
  Element.prototype.getAnimations ??= () => [];
  // Une ligne ou une vignette qui arrive se pose (socle-ui 8.0.0) : ici, tout de suite.
  Element.prototype.animate ??= () => {
    const animation = Object.assign(new EventTarget(), { cancel() {}, finish() {}, onfinish: null });
    return Object.assign(animation, { finished: Promise.resolve(animation) }) as unknown as Animation;
  };
}

// Chaque rendu de test est enveloppé dans `SocleProvider`, comme l’app (src/main.tsx) : confirmations, formulaires
// en modale et toasts de socle-ui en dépendent. Un test peut toujours passer son propre `wrapper`.
vi.mock("@testing-library/react", async (importOriginal) => {
  const original = await importOriginal<typeof import("@testing-library/react")>();
  const { createElement } = await import("react");
  const { SocleProvider } = await import("socle-ui");
  const { notifications } = await import("../src/shell/socle");
  // Toasts et centre de notifications seulement pour la coquille et les parcours : ailleurs, un toast (rôle
  // `alertdialog`) se confondrait avec la confirmation que le test cherche.
  const { expect } = await import("vitest");
  const withNotifications = () => /[\\/](tests|src[\\/]shell)[\\/]/.test(expect.getState().testPath ?? "");
  const Wrapper = ({ children }: { children: import("react").ReactNode }) =>
    createElement(SocleProvider, {
      density: "desktop",
      platform: "macos",
      storageKey: "test",
      notifications: withNotifications() ? notifications : undefined,
      children,
    });
  return {
    ...original,
    render: ((ui: Parameters<typeof original.render>[0], options: Parameters<typeof original.render>[1] = {}) =>
      original.render(ui, { wrapper: Wrapper, ...options })) as typeof original.render,
  };
});

// Les tests existants décrivent le profil créateur (agent Alfred, Plugins, Activité) ; un test du profil utilisateur
// le choisit lui-même.
beforeEach(async () => {
  const { useShell } = await import("../src/shell/store");
  useShell.setState({ profile: "creator" });
});

afterEach(async () => {
  cleanup();
  localStorage.clear();
  // L’état de configuration lu est commun à l’app : un test ne voit pas celui du précédent.
  const { resetModuleSetup } = await import("../src/features/setup/useModuleSetup");
  resetModuleSetup();
  // Les stores des domaines (automatisations, états, journal…) sont communs à l’app : un test repart de rien.
  const { forgetDomainStores } = await import("../src/shell/domainStore");
  forgetDomainStores();
  const { forgetLastKnown } = await import("../src/shell/lastKnown");
  forgetLastKnown();
  // La file de notifications est commune à l’app : un test ne voit pas les toasts du précédent.
  const { notifications } = await import("../src/shell/socle");
  notifications.clear();
  notifications.toastQueue.clear();
});
