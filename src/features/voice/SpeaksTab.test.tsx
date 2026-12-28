/** Réglages › Voix › Alfred parle : sa voix, sa vitesse, quand il parle, et ce qui se passe si un service se tait. */
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");
vi.hoisted(() => {
  HTMLElement.prototype.showPopover ??= () => {};
  HTMLElement.prototype.hidePopover ??= () => {};
});

import { invoke, pickFiles } from "../../lib/native";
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
/** La liste est là quand la ligne d’Alfred l’est. */
const listed = () => screen.findByRole("button", { name: "Écouter Alfred" });
const more = async (user: ReturnType<typeof userEvent.setup>, voice: string, action: string) => {
  const row = within(await screen.findByRole("group", { name: `Actions sur ${voice}` }));
  await user.click(row.getByRole("button", { name: "Plus d'actions" }));
  await user.click(await screen.findByRole("menuitem", { name: action }));
};

it("s’affiche tout de suite quand le cœur ne répond jamais, sans rien laisser changer", () => {
  vi.mocked(invoke).mockImplementation(() => new Promise(() => undefined));
  const started = performance.now();
  render();
  expect(screen.getByText("Il répond à voix haute")).toBeVisible();
  expect(screen.getByRole("switch", { name: /Voix/ })).toBeDisabled();
  expect(screen.queryByRole("button", { name: /Écouter/ })).not.toBeInTheDocument();
  expect(performance.now() - started).toBeLessThan(1000);
});

it("l’interrupteur coupe toute la voix, et on ne peut plus l’écouter", async () => {
  const user = userEvent.setup();
  render();
  await listed();
  const main = screen.getByRole("switch", { name: /Voix/ });
  await waitFor(() => expect(main).toBeChecked());
  await user.click(screen.getByRole("button", { name: /^Écouter :/ }));
  expect(core.sent("voice.speak")).toEqual([{ text: "Bonjour. Je suis Alfred, à votre service." }]);
  await user.click(main);
  await waitFor(() => expect(core.sent("voice.enabled.set")).toEqual([{ enabled: false }]));
  expect(screen.getByRole("button", { name: /^Écouter :/ })).toBeDisabled();
  expect(screen.getByText("Coupée")).toBeVisible();
});

it("la voix de l’ordinateur : ses voix ne se lisent qu’à ce moment, et la vitesse s’enregistre", async () => {
  const user = userEvent.setup();
  render();
  await listed();
  expect(core.sent("voice.voices")).toEqual([]);
  await more(user, "L’ordinateur", "Voix principale");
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
  core.library = { ...core.library, main: "computer" };
  core.down["voice.voices"] = "SAPI ne répond pas";
  render();
  expect(await screen.findByText(/n’ont pas pu être lues : SAPI ne répond pas/)).toBeVisible();
  // La voix choisie reste proposée.
  expect(screen.getByRole("button", { name: /Voix du système/ })).toHaveTextContent("thomas");
  expect(screen.queryByRole("alert")).not.toBeInTheDocument();
});

it("enregistre une voix, la contrôle et l’ajoute", async () => {
  const user = userEvent.setup();
  render();
  await listed();
  await user.click(screen.getByRole("button", { name: "Ajouter une voix" }));
  expect(await screen.findByRole("textbox", { name: "Nom" })).toHaveValue("Ma voix");
  await user.click(screen.getByRole("button", { name: "Enregistrer" }));
  expect(core.sent("voice.library.record.start")).toEqual([]);
  await user.click(screen.getByRole("button", { name: "Commencer" }));
  await user.click(await screen.findByRole("button", { name: "Arrêter" }));
  expect(await screen.findByText("Bon enregistrement")).toBeVisible();
  const text = screen.getByRole("textbox", { name: "Texte entendu" });
  expect((text as HTMLTextAreaElement).value).toContain("Presque tout !");
  await user.click(screen.getByRole("button", { name: "Ajouter" }));
  expect(await screen.findByRole("button", { name: "Écouter Ma voix" })).toBeVisible();
  expect(core.sent("voice.library.add")).toMatchObject([{ draft: core.draft.draft, name: "Ma voix" }]);
});

it("importe un fichier, dont la transcription remplit le texte ; fermer retire le brouillon", async () => {
  core.heard = "Bonsoir à tous.";
  core.draft = { ...core.draft, quality: "short", seconds: 7 };
  vi.mocked(pickFiles).mockResolvedValue(["/sons/camille.mp3"]);
  const user = userEvent.setup();
  render();
  await listed();
  await user.click(screen.getByRole("button", { name: "Ajouter une voix" }));
  await user.click(await screen.findByRole("button", { name: "Choisir un fichier son" }));
  expect(await screen.findByText(/10 à 20 secondes donnent une meilleure voix/)).toBeVisible();
  await waitFor(() => expect(screen.getByRole("textbox", { name: "Texte entendu" })).toHaveValue("Bonsoir à tous."));
  expect(core.sent("voice.library.import")).toEqual([{ path: "/sons/camille.mp3" }]);
  await user.keyboard("{Escape}");
  await waitFor(() => expect(core.sent("voice.library.draft.discard")).not.toEqual([]));
});

it("renomme et supprime une voix tout de suite, et revient en arrière si le cœur refuse", async () => {
  core.library = { ...core.library, voices: [{ id: "v1", name: "Camille", seconds: 12, createdAt: 0 }] };
  core.down["voice.library.remove"] = "disque plein";
  const user = userEvent.setup();
  render();
  await more(user, "Camille", "Supprimer");
  await user.click(await screen.findByRole("button", { name: "Supprimer" }));
  await waitFor(() => expect(core.sent("voice.library.remove")).toEqual([{ id: "v1" }]));
  expect(await screen.findByRole("button", { name: "Écouter Camille" })).toBeVisible();
  await user.click(screen.getByRole("button", { name: "Écouter Camille" }));
  expect(core.sent("voice.library.preview")).toMatchObject([{ id: "v1" }]);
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
  expect(screen.queryByText("Principale")).not.toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "Ouvrir Modèles" }));
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("modeles:autres");
  await more(user, "L’ordinateur", "Voix principale");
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
  if (status) useVoice.setState({ status: { ...status, dictation: false, pauseSendMs: 2000 } });
  await user.click(replies);
  await waitFor(() => expect(core.sent("voice.settings.set")).toHaveLength(1));
  expect(core.config).toMatchObject({
    readReplies: false,
    dictation: false,
    pauseSendMs: 2000,
  });
});

it("un refus du cœur remet la voix d’avant", async () => {
  core.down["voice.library.main"] = "disque plein";
  const user = userEvent.setup();
  render();
  await listed();
  await more(user, "L’ordinateur", "Voix principale");
  await waitFor(() => expect(core.sent("voice.library.main")).toHaveLength(1));
  await waitFor(() => expect(screen.queryByRole("button", { name: /Voix du système/ })).not.toBeInTheDocument());
});

it("une bibliothèque sans réponse : la page s’affiche quand même", async () => {
  const answer = vi.mocked(invoke).getMockImplementation();
  vi.mocked(invoke).mockImplementation((command, args) =>
    command === "voice.library.list" ? new Promise(() => undefined) : (answer?.(command, args) as Promise<never>),
  );
  render();
  expect(await screen.findByText("Il répond à voix haute")).toBeVisible();
  expect(screen.getByRole("button", { name: "Ajouter une voix" })).toBeDisabled();
});

it("un état non relu garde les valeurs déjà lues et dit la panne en tête, avec « Réessayer »", async () => {
  core.down["voice.status"] = "Le cœur ne répond pas.";
  const user = userEvent.setup();
  render();
  expect(await screen.findByText("État de la voix non lu")).toBeVisible();
  expect(screen.getByText("Le cœur ne répond pas.")).toBeVisible();
  expect(await listed()).toBeVisible();
  core.down = {};
  await user.click(screen.getByRole("button", { name: "Réessayer" }));
  await waitFor(() => expect(screen.queryByText("État de la voix non lu")).not.toBeInTheDocument());
});

it("des réglages jamais lus : la panne prend leur place, avec « Réessayer »", async () => {
  core.down["voice.settings.get"] = "base indisponible";
  const user = userEvent.setup();
  render();
  expect(await screen.findByText("Réglages de la voix indisponibles")).toBeVisible();
  expect(screen.queryByRole("button", { name: /Écouter/ })).not.toBeInTheDocument();
  core.down = {};
  await user.click(screen.getByRole("button", { name: "Réessayer" }));
  expect(await listed()).toBeVisible();
});
