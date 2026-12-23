/**
 * Réglages › Voix › Vous parlez : dictée, langue, silences, conversation à la voix (AP-12), et la ligne « ici ou en
 * ligne » de la transcription : aucun travail ne part en ligne sans une clé qui marche.
 */
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
  HTMLElement.prototype.showPopover ??= () => {};
  HTMLElement.prototype.hidePopover ??= () => {};
});

import { invoke } from "../../lib/native";
import { forgetLastKnown } from "../../shell/lastKnown";
import { useNotifications } from "../../shell/notifications";
import { renderSections } from "../space/sections.test-helper";
import { useListensTab } from "./ListensTab";
import { useVoice } from "./store";
import { fakeVoice, feature, GO } from "./voiceTabs.test-helper";

const OPENAI = "https://api.openai.com/v1";
const WORK = "Transcrire votre voix";
let core: ReturnType<typeof fakeVoice>;

beforeEach(() => {
  forgetLastKnown();
  useNotifications.setState({ items: [], toasts: [] });
  useVoice.setState({ status: undefined, statusError: undefined, dictation: "idle", speaking: false });
  core = fakeVoice();
});

const render = () => renderSections(useListensTab, "Voix");
const place = async (name: "Ici" | "En ligne") =>
  within(await screen.findByRole("radiogroup", { name: new RegExp(WORK) })).getByRole("radio", { name });
const slider = (name: string) => screen.findByRole("slider", { name: new RegExp(name) });

it("s’affiche tout de suite quand le cœur ne répond jamais", () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => undefined));
  const started = performance.now();
  render();
  expect(screen.getByText("Votre phrase part après")).toBeVisible();
  expect(screen.getByText("Conversation à la voix")).toBeVisible();
  expect(screen.queryByRole("slider")).not.toBeInTheDocument();
  expect(performance.now() - started).toBeLessThan(1000);
});

it("la dictée, sa langue et le silence qui envoie s’enregistrent tout de suite ; aucun micro ne s’ouvre", async () => {
  const user = userEvent.setup();
  render();
  await user.click(await screen.findByRole("radio", { name: "Anglais" }));
  await waitFor(() => expect(core.config.language).toBe("en"));
  const pause = await slider("Dictée");
  expect(pause).toHaveAttribute("aria-valuetext", expect.stringMatching(/^1,5\ss$/));
  pause.focus();
  await user.keyboard("{End}");
  await waitFor(() => expect(core.config.pauseSendMs).toBe(0));
  expect(pause).toHaveAttribute("aria-valuetext", "au clic");
  await user.click(screen.getByRole("switch", { name: "Dictée" }));
  await waitFor(() => expect(core.config.dictation).toBe(false));
  expect(core.sent("voice.listen.start")).toEqual([]);
});

it("la conversation à la voix (AP-12) se règle telle que le cœur la garde", async () => {
  const user = userEvent.setup();
  render();
  const silence = await slider("Conversation");
  await waitFor(() => expect(silence).toBeEnabled());
  expect(silence).toHaveAttribute("aria-valuetext", expect.stringMatching(/^0,9\ss$/));
  silence.focus();
  await user.keyboard("{End}");
  await waitFor(() => expect(core.live.endSilenceMs).toBe(1600));
  expect(screen.getByRole("radio", { name: "Jamais" })).toBeChecked();
  await user.click(screen.getByRole("radio", { name: "1 min" }));
  await user.click(screen.getByRole("switch", { name: "Couper Alfred en parlant, avec un casque" }));
  await waitFor(() => expect(core.live).toEqual({ endSilenceMs: 1600, idleSeconds: 60, bargeIn: false }));
});

it("une valeur réglée ailleurs reste montrée", async () => {
  core.live = { endSilenceMs: 1400, idleSeconds: 45, bargeIn: true };
  core.config = { ...core.config, pauseSendMs: 2500, language: "it" };
  render();
  await waitFor(async () =>
    expect(await slider("Conversation")).toHaveAttribute("aria-valuetext", expect.stringMatching(/^1,4\ss$/)),
  );
  expect(await slider("Dictée")).toHaveAttribute("aria-valuetext", expect.stringMatching(/^2,5\ss$/));
  expect(screen.getByRole("radio", { name: "45 s" })).toBeChecked();
  expect(screen.getByRole("radio", { name: "it" })).toBeChecked();
});

it("la conversation non lue le dit, ne laisse rien changer, et relit sur « Réessayer »", async () => {
  core.down["pill.live.settings"] = "base indisponible";
  const user = userEvent.setup();
  render();
  expect(await screen.findByText("Les réglages de la conversation à la voix n’ont pas pu être lus")).toBeVisible();
  expect(await slider("Conversation")).toBeDisabled();
  expect(screen.getByRole("switch", { name: /Couper Alfred/ })).toBeDisabled();
  core.down = {};
  core.live = { endSilenceMs: 1200, idleSeconds: 60, bargeIn: false };
  await user.click(screen.getByRole("button", { name: "Réessayer" }));
  await waitFor(() => expect(screen.getByRole("switch", { name: /Couper Alfred/ })).toBeEnabled());
  expect(screen.getByRole("switch", { name: /Couper Alfred/ })).not.toBeChecked();
  expect(core.sent("pill.live.setSettings")).toEqual([]);
});

it("ici : le menu change de modèle ; un modèle absent se télécharge avec son avancement", async () => {
  const user = userEvent.setup();
  render();
  await user.click(await screen.findByRole("button", { name: /Whisper moyen/ }));
  await user.click(await screen.findByRole("menuitemradio", { name: /Whisper grand/ }));
  await waitFor(() =>
    expect(core.sent("ai.downloadLocalModel")).toEqual([{ capability: "transcription", model: "large" }]),
  );
  expect(await screen.findByRole("progressbar", { name: new RegExp(WORK) })).toBeVisible();
});

it("ici, sans modèle : la ligne propose de le télécharger, avec sa taille, et ne le dit pas deux fois", async () => {
  core.locals[0] = {
    ...core.locals[0],
    current: null,
    wanted: "medium",
    options: core.locals[0].options.map((one) => ({ ...one, installed: false })),
  };
  const user = userEvent.setup();
  render();
  await user.click(await screen.findByRole("button", { name: /^Télécharger, 1,5/ }));
  await waitFor(() =>
    expect(core.sent("ai.downloadLocalModel")).toEqual([{ capability: "transcription", model: "medium" }]),
  );
});

it("en ligne sans clé : la place ne change qu’avec une clé qui marche ; une clé refusée se dit, sans être montrée", async () => {
  const user = userEvent.setup();
  const view = render();
  await user.click(await place("En ligne"));
  const key = await screen.findByLabelText("Clé du service", { selector: "input" });
  // Ouvrir la saisie ne range rien et n’appelle aucun service.
  expect(core.sent("ai.setProvider")).toEqual([]);
  expect(core.sent("ai.listModels")).toEqual([]);

  await user.type(key, "mauvaise{Enter}");
  expect(await screen.findByText("Clé refusée par le service (401).")).toBeVisible();
  expect(core.sent("ai.setProvider")).toEqual([]);

  await user.clear(key);
  await user.type(key, "bonne{Enter}");
  await waitFor(() =>
    expect(core.sent("ai.setProvider")).toEqual([
      {
        capability: "transcription",
        mode: "remote",
        remote: { baseUrl: OPENAI, model: "whisper-1", voice: "" },
        key: "bonne",
      },
    ]),
  );
  expect(await screen.findByRole("button", { name: /whisper-1/ })).toBeVisible();
  expect(screen.queryByLabelText("Clé du service", { selector: "input" })).not.toBeInTheDocument();
  expect(await place("En ligne")).toBeChecked();
  expect(view.container.innerHTML).not.toContain("bonne");
  expect(JSON.stringify(useNotifications.getState())).not.toContain("bonne");
});

it("« Rester ici » referme la saisie : rien n’a changé", async () => {
  const user = userEvent.setup();
  render();
  await user.click(await place("En ligne"));
  await user.click(await screen.findByRole("button", { name: "Rester ici" }));
  await waitFor(async () => expect(await place("Ici")).toBeChecked());
  expect(core.sent("ai.setProvider")).toEqual([]);
});

it("une clé déjà connue ne se redemande pas", async () => {
  core.providers = {
    ...core.providers,
    providers: [feature("transcription"), feature("llm", { baseUrl: OPENAI, model: "gros", hasKey: true })],
  };
  const user = userEvent.setup();
  render();
  await user.click(await place("En ligne"));
  await waitFor(() =>
    expect(core.sent("ai.setProvider")).toEqual([
      { capability: "transcription", mode: "remote", remote: { baseUrl: OPENAI, model: "whisper-1", voice: "" } },
    ]),
  );
  expect(screen.queryByLabelText("Clé du service", { selector: "input" })).not.toBeInTheDocument();
});

it("revenir ici garde l’API : elle se reprend d’un clic, avec le même modèle", async () => {
  const mine = { baseUrl: OPENAI, model: "gpt-4o-transcribe", hasKey: true };
  core.providers = {
    ...core.providers,
    providers: [feature("transcription", { ...mine, mode: "remote", effective: "remote", effectiveModel: mine.model })],
  };
  const user = userEvent.setup();
  render();
  expect(await place("En ligne")).toBeChecked();
  // Le menu ne demande sa liste au service qu’à son ouverture.
  expect(core.sent("ai.listModels")).toEqual([]);
  await user.click(await place("Ici"));
  await waitFor(() => expect(core.sent("ai.setProvider")).toEqual([{ capability: "transcription", mode: "local" }]));
  await user.click(await place("En ligne"));
  await waitFor(() =>
    expect(core.sent("ai.setProvider").at(-1)).toEqual({
      capability: "transcription",
      mode: "remote",
      remote: { baseUrl: OPENAI, model: "gpt-4o-transcribe", voice: "" },
    }),
  );
});

it("le menu en ligne lit la liste du service à l’ouverture, une fois, et prend un modèle d’un clic", async () => {
  const mine = { baseUrl: OPENAI, model: "whisper-1", hasKey: true };
  core.providers = {
    ...core.providers,
    providers: [feature("transcription", { ...mine, mode: "remote", effective: "remote", effectiveModel: mine.model })],
  };
  core.api.models = ["whisper-1", "gpt-4o-transcribe"];
  const user = userEvent.setup();
  render();
  const menu = await screen.findByRole("button", { name: /whisper-1/ });
  await user.click(menu);
  expect(await screen.findByRole("menuitemradio", { name: "gpt-4o-transcribe" })).toBeVisible();
  await user.keyboard("{Escape}");
  await user.click(menu);
  await user.click(await screen.findByRole("menuitemradio", { name: "gpt-4o-transcribe" }));
  await waitFor(() => expect(core.providers.providers[0].model).toBe("gpt-4o-transcribe"));
  expect(core.sent("ai.listModels")).toHaveLength(1);
});

it("« Autres modèles… » : une liste muette laisse saisir le nom, et le modèle actuel reste", async () => {
  core.providers = {
    ...core.providers,
    providers: [
      feature("transcription", {
        baseUrl: OPENAI,
        model: "whisper-1",
        hasKey: true,
        mode: "remote",
        effective: "remote",
        effectiveModel: "whisper-1",
      }),
    ],
  };
  core.down["ai.listModels"] = "Le service ne répond pas.";
  const user = userEvent.setup();
  render();
  await user.click(await screen.findByRole("button", { name: /whisper-1/ }));
  await user.click(await screen.findByRole("menuitemradio", { name: "Autres modèles…" }));
  const name = await screen.findByRole("textbox", { name: /Modèle/ });
  expect(name).toHaveValue("whisper-1");
  expect(screen.getByText("Le service ne répond pas.")).toBeVisible();
  await user.clear(name);
  await user.type(name, "whisper-2");
  await user.click(screen.getByRole("button", { name: "Enregistrer" }));
  await waitFor(() => expect(core.providers.providers[0].model).toBe("whisper-2"));
});

it("les places illisibles : leur section le dit, la dictée reste réglable", async () => {
  core.down["ai.providers"] = "trousseau verrouillé";
  const user = userEvent.setup();
  render();
  expect(await screen.findByText("trousseau verrouillé")).toBeVisible();
  expect(await screen.findByRole("switch", { name: "Dictée" })).toBeEnabled();
  core.down = {};
  await user.click(screen.getByRole("button", { name: "Réessayer" }));
  expect(await place("Ici")).toBeChecked();
});

it("un gros modèle en cours : l’avancement se lit en clair", async () => {
  core.locals[0] = {
    ...core.locals[0],
    downloading: { model: "medium", received: 0.8 * GO, total: 1.5 * GO },
  };
  render();
  const bar = await screen.findByRole("progressbar", { name: new RegExp(WORK) });
  expect(bar).toHaveAttribute("aria-valuetext", expect.stringMatching(/^800\sMo \/ 1,5\sGo$/));
});
