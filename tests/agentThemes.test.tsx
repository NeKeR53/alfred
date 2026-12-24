/**
 * Thème demandé à l’agent, de bout en bout avec le faux cœur : l’agent suit `alfred guide theme`, le cœur pose la
 * question à l’interface (`agent:theme`), qui refuse un thème illisible, puis enregistre « Bleu nuit » et l’applique
 * à l’écran sans relance.
 */
import "./support/dom";
import { readFileSync } from "node:fs";
import { render, waitFor } from "@testing-library/react";
import { expect, it } from "vitest";
import { App } from "../src/App";
import { useAppearanceStore } from "../src/shell/appearance";
import { FakeBackend } from "./support/fakeBackend";
import { builtModules } from "./support/fixtures";
import { findNavigation } from "./support/shell";

const marche = readFileSync(`${process.cwd()}/docs/espace/marches/theme.md`, "utf8");
/** Ce que l’agent envoie par `alfred theme save --json @<fichier>` dans l’exemple de la marche. */
const request = JSON.parse(marche.split("```json\n")[1].split("\n```")[0]) as {
  use: boolean;
  theme: { name: string; light: Record<string, string> };
};

it("l’agent crée le thème Bleu nuit et l’active : l’écran change tout de suite", async () => {
  const backend = new FakeBackend().install().withSpace("/Users/lea/Maison", "Maison", builtModules());
  render(<App />);
  await findNavigation();

  // Un texte illisible : refusé, avec la paire en défaut, et rien n’est écrit.
  const unreadable = { ...request.theme, light: { ...request.theme.light, fg: request.theme.light.surface } };
  const refused = await backend.ask("agent:theme", { action: "save", theme: unreadable, use: true });
  expect(refused.error).toMatch(/rien n’est enregistré[\s\S]*light : fg \(\S+\) sur surface/);
  expect(backend.themes.size).toBe(0);

  const checked = await backend.ask("agent:theme", { action: "check", theme: request.theme });
  expect(checked.result).toMatchObject({ ok: true });
  const saved = await backend.ask("agent:theme", { action: "save", ...request });
  expect(saved.error).toBeUndefined();
  expect(saved.result).toMatchObject({ saved: "bleu-nuit", active: "bleu-nuit", undo: "alfred theme use neutre" });
  expect(JSON.parse(backend.themes.get("bleu-nuit") ?? "{}")).toMatchObject({ label: "Bleu nuit" });
  expect(backend.settings.get("appearance.socleTheme")).toBe("bleu-nuit");
  // Le thème que la racine passe à SocleProvider (`src/main.tsx`) : l’écran le prend sans relancer, et le garde
  // pour le prochain lancement.
  await waitFor(() => expect(useAppearanceStore.getState().theme?.signature?.navIndicator).toBe("bar"));
  expect(JSON.parse(localStorage.getItem("alfred.appearance") ?? "{}").themeName).toBe("bleu-nuit");

  // Et l’agent sait revenir en arrière.
  const listed = await backend.ask("agent:theme", { action: "list" });
  expect(listed.result).toMatchObject({ active: "bleu-nuit", user: [{ name: "bleu-nuit", label: "Bleu nuit" }] });
  await backend.ask("agent:theme", { action: "use", name: "neutre" });
  await waitFor(() => expect(useAppearanceStore.getState().theme).toBeUndefined());
  expect(backend.settings.get("appearance.socleTheme")).toBe("neutre");
});
