/** Un thème modifié sans changer de nom se voit aussi dans les autres fenêtres (pastille, calque, fenêtres de page). */
import { SOCLE_THEMES, type SocleTheme, serializeTheme } from "socle-ui";
import { expect, it } from "vitest";
import { FakeBackend } from "../../tests/support/fakeBackend";
import { accentColor } from "../runtime/accent";
import { useAppearanceStore } from "./appearance";

const teal = accentColor("teal") ?? "";
const green = accentColor("green") ?? "";
const themed = (accent: string): SocleTheme => ({
  ...(SOCLE_THEMES[1] as SocleTheme),
  name: "maison",
  light: { accent },
});

it("les agents près de l’heure : le choix d’une fenêtre se voit dans les autres, sans redémarrer (AP-160)", async () => {
  new FakeBackend().install();
  const layout = () => useAppearanceStore.getState().agentsLayout;
  expect(layout()).toBe("line");
  const cached = JSON.parse(localStorage.getItem("alfred.appearance") ?? "{}");
  localStorage.setItem("alfred.appearance", JSON.stringify({ ...cached, agentsLayout: "arc" }));
  window.dispatchEvent(new StorageEvent("storage", { key: "alfred.appearance" }));
  expect(layout()).toBe("arc");
  await useAppearanceStore.getState().setAgentsLayout("line");
  expect(JSON.parse(localStorage.getItem("alfred.appearance") ?? "{}").agentsLayout).toBe("line");
});

it("une autre fenêtre change les couleurs du thème actif : celle-ci les prend et garde le nouveau thème", async () => {
  const backend = new FakeBackend().install();
  const accent = () => useAppearanceStore.getState().theme?.light?.accent;
  backend.themes.set("maison", serializeTheme(themed(teal)));
  await useAppearanceStore.getState().reloadThemes();
  await useAppearanceStore.getState().setThemeName("maison");
  expect(accent()).toBe(teal);

  backend.themes.set("maison", serializeTheme(themed(green)));
  const cached = JSON.parse(localStorage.getItem("alfred.appearance") ?? "{}");
  localStorage.setItem("alfred.appearance", JSON.stringify({ ...cached, theme: themed(green) }));
  window.dispatchEvent(new StorageEvent("storage", { key: "alfred.appearance" }));
  expect(accent()).toBe(green);
  // Une préférence changée ensuite ici ne ramène pas l’ancienne couleur.
  await useAppearanceStore.getState().reloadThemes();
  await useAppearanceStore.getState().setTextScale(1.1);
  expect(accent()).toBe(green);
});
