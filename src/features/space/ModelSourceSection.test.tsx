import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, expect, it, vi } from "vitest";

vi.mock("../../lib/native");
vi.mock("../../shell/notifications", () => ({ notify: vi.fn() }));
vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => {},
    removeEventListener: () => {},
  })) as unknown as typeof window.matchMedia;
  HTMLDialogElement.prototype.showModal ??= function (this: HTMLDialogElement) {
    this.setAttribute("open", "");
  };
  HTMLDialogElement.prototype.close ??= function (this: HTMLDialogElement) {
    this.removeAttribute("open");
    this.dispatchEvent(new Event("close"));
  };
});

import { invoke, onNativeEvent } from "../../lib/native";
import { describeSource, type ModelSource, useModelSourceSections } from "./ModelSourceSection";
import { renderSections } from "./sections.test-helper";

const ARTIFACTORY = "https://jfrog.exemple.fr/artifactory/api/huggingfaceml/hf-remote";
let source: ModelSource;
let saved: unknown;

beforeEach(() => {
  saved = undefined;
  source = {
    endpoint: "https://huggingface.co",
    host: "huggingface.co",
    origin: "default",
    custom: null,
    hasToken: false,
    envEndpoint: false,
    envToken: false,
    loginToken: false,
    cacheDir: "/Users/moi/.cache/huggingface/hub",
  };
  vi.mocked(onNativeEvent).mockImplementation(() => () => {});
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "models.source") return source;
    if (command === "models.setSource") {
      saved = args;
      const { endpoint, token } = args as { endpoint: string | null; token?: string | null };
      source = {
        ...source,
        endpoint: endpoint ?? "https://huggingface.co",
        host: endpoint ? "jfrog.exemple.fr" : "huggingface.co",
        origin: endpoint ? "setting" : "default",
        custom: endpoint,
        hasToken: typeof token === "string" || (token === undefined && source.hasToken),
      };
      return source;
    }
    throw new Error(`Commande inattendue : ${command}`);
  });
});

/** Change l’origine dans le formulaire ouvert. */
async function openForm(user: ReturnType<typeof userEvent.setup>, name: "Une autre adresse" | "Modifier") {
  await user.click(await screen.findByRole(name === "Modifier" ? "button" : "radio", { name }));
  return within(await screen.findByRole("dialog", { name: "Source des modèles" }));
}

it("dit d’où viennent les modèles ; Hugging Face sans autre réglage", async () => {
  renderSections(useModelSourceSections);
  const group = await screen.findByRole("radiogroup", { name: "Les modèles d’ici viennent de" });
  expect(within(group).getByRole("radio", { name: "Hugging Face" })).toBeChecked();
  expect(screen.queryByRole("button", { name: "Modifier" })).toBeNull();
  expect(describeSource(source)).toMatch(/^Hugging Face \(huggingface\.co\)\. Les modèles sont rangés.*\.cache/);
});

it("nomme la variable HF_ENDPOINT quand elle décide", async () => {
  source = { ...source, origin: "env", host: "miroir.exemple.fr", envEndpoint: true };
  renderSections(useModelSourceSections);
  expect(await screen.findByText(/miroir\.exemple\.fr, d’après la variable HF_ENDPOINT/)).toBeInTheDocument();
});

it("enregistre l’adresse d’un Artifactory et son jeton", async () => {
  const user = userEvent.setup();
  renderSections(useModelSourceSections);
  const form = await openForm(user, "Une autre adresse");
  await user.type(form.getByRole("textbox", { name: /Adresse du miroir/ }), ARTIFACTORY);
  await user.type(form.getByLabelText(/^Jeton/), "jeton-secret");
  await user.click(form.getByRole("button", { name: "Enregistrer" }));
  await waitFor(() => expect(saved).toEqual({ endpoint: ARTIFACTORY, token: "jeton-secret" }));
  expect(await screen.findByText("jfrog.exemple.fr")).toBeInTheDocument();
  expect(screen.getByText("Avec son jeton")).toBeInTheDocument();
  expect(screen.queryByText(/jeton-secret/)).not.toBeInTheDocument();
});

it("renoncer au formulaire laisse Hugging Face", async () => {
  const user = userEvent.setup();
  renderSections(useModelSourceSections);
  const form = await openForm(user, "Une autre adresse");
  await user.click(form.getByRole("button", { name: "Annuler" }));
  await waitFor(() => expect(screen.getByRole("radio", { name: "Hugging Face" })).toBeChecked());
  expect(saved).toBeUndefined();
});

it("garde le jeton tant que l’adresse ne change pas ; revenir à Hugging Face l’efface, après accord", async () => {
  source = {
    ...source,
    origin: "setting",
    custom: ARTIFACTORY,
    endpoint: ARTIFACTORY,
    host: "jfrog.exemple.fr",
    hasToken: true,
  };
  const user = userEvent.setup();
  renderSections(useModelSourceSections);
  const form = await openForm(user, "Modifier");
  expect(form.getByText(/Laisser vide pour conserver le jeton enregistré/)).toBeInTheDocument();
  await user.click(form.getByRole("button", { name: "Enregistrer" }));
  await waitFor(() => expect(saved).toEqual({ endpoint: ARTIFACTORY }));

  saved = undefined;
  await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
  await user.click(screen.getByRole("radio", { name: "Hugging Face" }));
  let confirm = within(await screen.findByRole("alertdialog", { name: "Quitter jfrog.exemple.fr ?" }));
  await user.click(confirm.getByRole("button", { name: "Annuler" }));
  await waitFor(() => expect(screen.getByRole("radio", { name: "Une autre adresse" })).toBeChecked());
  expect(saved).toBeUndefined();
  await user.click(screen.getByRole("radio", { name: "Hugging Face" }));
  confirm = within(await screen.findByRole("alertdialog", { name: "Quitter jfrog.exemple.fr ?" }));
  await user.click(confirm.getByRole("button", { name: "Revenir à Hugging Face" }));
  await waitFor(() => expect(saved).toEqual({ endpoint: null, token: null }));
});

it("refuse une adresse qui n’en est pas une", async () => {
  const user = userEvent.setup();
  renderSections(useModelSourceSections);
  const form = await openForm(user, "Une autre adresse");
  await user.type(form.getByRole("textbox", { name: /Adresse du miroir/ }), "jfrog.exemple.fr");
  await user.click(form.getByRole("button", { name: "Enregistrer" }));
  expect(await screen.findByText(/Saisissez l’adresse du miroir/)).toBeInTheDocument();
  expect(saved).toBeUndefined();
});
