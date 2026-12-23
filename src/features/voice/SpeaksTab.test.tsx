/** Réglages › Voix › Alfred parle : sa voix, sa vitesse, quand il parle, et ce qui se passe si un service se tait. */
import { screen, waitFor } from "@testing-library/react";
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

import { invoke, pickFile } from "../../lib/native";
import { forgetLastKnown } from "../../shell/lastKnown";
import { SETTINGS_SECTION } from "../../shell/navigationLayout";
import { useShell } from "../../shell/store";
import { renderSections } from "../space/sections.test-helper";
import { useSpeaksTab } from "./SpeaksTab";
import { useVoice } from "./store";
import { fakeVoice } from "./voiceTabs.test-helper";

let core: ReturnType<typeof fakeVoice>;

beforeEach(() => {
  forgetLastKnown();
  useVoice.setState({ status: undefined, statusError: undefined, dictation: "idle", speaking: false });
  core = fakeVoice();
});

const render = () => renderSections(useSpeaksTab, "Voix");
const tile = (name: RegExp) => screen.findByRole("radio", { name });

it("s’affiche tout de suite quand le cœur ne répond jamais, sans rien laisser changer", () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => undefined));
  const started = performance.now();
  render();
  expect(screen.getByText("Il répond à voix haute")).toBeVisible();
  expect(screen.getByRole("switch", { name: /Voix/ })).toBeDisabled();
  expect(screen.queryByRole("radio")).not.toBeInTheDocument();
  expect(performance.now() - started).toBeLessThan(1000);
});

it("l’interrupteur coupe toute la voix, et on ne peut plus l’écouter", async () => {
  const user = userEvent.setup();
  render();
  await tile(/^Alfred/);
  const main = screen.getByRole("switch", { name: /Voix/ });
  await waitFor(() => expect(main).toBeChecked());
  await user.click(screen.getByRole("button", { name: /Écouter/ }));
  expect(core.sent("voice.speak")).toEqual([{ text: "Bonjour. Je suis Alfred, à votre service." }]);
  await user.click(main);
  await waitFor(() => expect(core.sent("voice.enabled.set")).toEqual([{ enabled: false }]));
  expect(screen.getByRole("button", { name: /Écouter/ })).toBeDisabled();
  expect(screen.getByText("Coupée")).toBeVisible();
});

it("la voix de l’ordinateur : ses voix ne se lisent qu’à ce moment, et la vitesse s’enregistre", async () => {
  const user = userEvent.setup();
  render();
  await user.click(await tile(/^L’ordinateur/));
  await waitFor(() => expect(core.config.ttsBackend).toBe("system"));
  await user.click(await screen.findByRole("button", { name: /Voix du système/ }));
  await user.click(await screen.findByRole("option", { name: "Thomas · fr-FR" }));
  await waitFor(() => expect(core.config.voice).toBe("thomas"));
  const speed = screen.getByRole("slider", { name: "Vitesse de la voix" });
  speed.focus();
  await user.keyboard("{ArrowRight}");
  await waitFor(() => expect(core.config.rate).toBe(170));
});

it("les voix de l’ordinateur illisibles : seule leur liste le dit", async () => {
  core.config = { ...core.config, ttsBackend: "system", voice: "thomas" };
  core.down["voice.voices"] = "SAPI ne répond pas";
  render();
  expect(await screen.findByText(/n’ont pas pu être lues : SAPI ne répond pas/)).toBeVisible();
  // La voix choisie reste proposée.
  expect(screen.getByRole("button", { name: /Voix du système/ })).toHaveTextContent("thomas");
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
});

it("une voix à vous : rien ne change avant l’enregistrement, et il reste connu quand Alfred reprend sa voix", async () => {
  const user = userEvent.setup();
  render();
  await user.click(await tile(/^Une voix à vous/));
  expect(await screen.findByText("Votre enregistrement")).toBeVisible();
  expect(core.sent("voice.settings.set")).toEqual([]);

  await user.click(screen.getByRole("button", { name: /Modifier : Votre enregistrement/ }));
  await user.type(await screen.findByRole("textbox", { name: /Chemin/ }), "/sons/moi.wav");
  await user.click(screen.getByRole("button", { name: "Enregistrer" }));
  // Le texte de la voix d’Alfred ne décrit pas cet enregistrement : il est demandé.
  await waitFor(() =>
    expect(core.config).toMatchObject({ qwenReference: "/sons/moi.wav", ttsBackend: "qwen", qwenReferenceText: "" }),
  );
  await user.type(await screen.findByRole("textbox", { name: /Texte de l’enregistrement/ }), "Bonsoir.{Enter}");
  await waitFor(() => expect(core.config.qwenReferenceText).toBe("Bonsoir."));

  await user.click(await tile(/^Alfred/));
  await waitFor(() => expect(core.config).toMatchObject({ qwenReference: null, qwenOwnReference: "/sons/moi.wav" }));
  await user.click(await tile(/^Une voix à vous/));
  await waitFor(() => expect(core.config.qwenReference).toBe("/sons/moi.wav"));
  expect(core.config.qwenReferenceText).toBe("Bonsoir.");
  expect(vi.mocked(pickFile)).not.toHaveBeenCalled();
});

it("la voix d’Alfred pas encore là : dit quelle voix parle, et la télécharge", async () => {
  core.installed = false;
  core.locals[1] = { ...core.locals[1], options: core.locals[1].options.map((one) => ({ ...one, installed: false })) };
  const user = userEvent.setup();
  render();
  expect(
    await screen.findByText("La voix d’Alfred n’est pas installée : en attendant, la voix du système parle."),
  ).toBeVisible();
  await user.click(await screen.findByRole("button", { name: /^Télécharger, 2,9/ }));
  expect(await screen.findByRole("progressbar", { name: /voix d’Alfred/ })).toBeVisible();
  expect(core.sent("ai.downloadLocalModel")).toEqual([{ capability: "speech", model: "qwen" }]);
});

it("la voix en ligne se dit, mène à Modèles, et choisir une voix la reprend ici", async () => {
  core.speechOnline = true;
  const user = userEvent.setup();
  render();
  expect(await screen.findByText(/La voix vient d’un service en ligne/)).toBeVisible();
  for (const radio of screen.getAllByRole("radio")) expect(radio).not.toBeChecked();
  await user.click(screen.getByRole("button", { name: "Ouvrir Modèles" }));
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("modeles:autres");
  await user.click(await tile(/^L’ordinateur/));
  await waitFor(() => expect(core.sent("ai.setProvider")).toEqual([{ capability: "speech", mode: "local" }]));
  await waitFor(() => expect(core.config.ttsBackend).toBe("system"));
});

// Refonte des Réglages, 2.6 : l’état de la voix n’a qu’une source, `status`. Un autre réglage ne réécrit pas une copie
// périmée de la dictée par-dessus.
it("garde la dictée de l’état quand on change un autre réglage", async () => {
  const user = userEvent.setup();
  render();
  const replies = await screen.findByRole("switch", { name: "quand vous lui parlez" });
  await waitFor(() => expect(useVoice.getState().status).toBeDefined());
  const status = useVoice.getState().status;
  if (status)
    useVoice.setState({ status: { ...status, dictation: false, readNotifications: true, pauseSendMs: 2000 } });
  await user.click(replies);
  await waitFor(() => expect(core.sent("voice.settings.set")).toHaveLength(1));
  expect(core.config).toMatchObject({
    readReplies: false,
    dictation: false,
    readNotifications: true,
    pauseSendMs: 2000,
  });
});

it("un refus du cœur remet la voix d’avant", async () => {
  core.down["voice.settings.set"] = "disque plein";
  const user = userEvent.setup();
  render();
  await user.click(await tile(/^L’ordinateur/));
  await waitFor(() => expect(screen.getByRole("radio", { name: /^Alfred/ })).toBeChecked());
});

it("un état non relu garde les valeurs déjà lues et dit la panne en tête, avec « Réessayer »", async () => {
  core.down["voice.status"] = "Le cœur ne répond pas.";
  const user = userEvent.setup();
  render();
  expect(await screen.findByText("État de la voix non lu")).toBeVisible();
  expect(screen.getByText("Le cœur ne répond pas.")).toBeVisible();
  expect(await tile(/^Alfred/)).toBeChecked();
  core.down = {};
  await user.click(screen.getByRole("button", { name: "Réessayer" }));
  await waitFor(() => expect(screen.queryByText("État de la voix non lu")).not.toBeInTheDocument());
});

it("des réglages jamais lus : la panne prend leur place, avec « Réessayer »", async () => {
  core.down["voice.settings.get"] = "base indisponible";
  const user = userEvent.setup();
  render();
  expect(await screen.findByText("Réglages de la voix indisponibles")).toBeVisible();
  expect(screen.queryByRole("radio")).not.toBeInTheDocument();
  core.down = {};
  await user.click(screen.getByRole("button", { name: "Réessayer" }));
  expect(await tile(/^Alfred/)).toBeChecked();
});
