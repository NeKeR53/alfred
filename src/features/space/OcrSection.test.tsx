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
});

import { invoke, onNativeEvent } from "../../lib/native";
import { type OcrModel, useOcrSection } from "./OcrSection";
import { renderSections } from "./sections.test-helper";

/** La ligne dit à quoi sert le modèle, puis son état. */
const PURPOSE =
  "Lit le texte des images, des photos de documents et des PDF scannés (OCR), en français comme dans 50 autres langues.";

let model: OcrModel;

beforeEach(() => {
  model = {
    model: "PaddlePaddle PP-OCRv6 small",
    sizeMb: 30,
    status: "missing",
    received: null,
    total: null,
    error: null,
    damaged: null,
  };
  vi.mocked(onNativeEvent).mockImplementation(() => () => {});
  vi.mocked(invoke).mockImplementation(async (command) => {
    if (command === "ocr.model") return model;
    if (command === "ocr.download") {
      model = { ...model, status: "downloading", received: 10 * 1024 * 1024, total: 30 * 1024 * 1024 };
      return model;
    }
    throw new Error(`Commande inattendue : ${command}`);
  });
});

it("annonce la taille, puis télécharge le modèle à la demande", async () => {
  const user = userEvent.setup();
  renderSections(() => [useOcrSection()]);
  expect(await screen.findByText(/Environ 30 Mo à télécharger une seule fois/)).toBeInTheDocument();
  await user.click(screen.getByRole("button", { name: "Télécharger" }));
  await waitFor(() =>
    expect(screen.getByText(`${PURPOSE} Téléchargement en cours : 10 Mo sur 30 Mo`)).toBeInTheDocument(),
  );
});

it("dit le modèle prêt, avec sa version, sans bouton", async () => {
  model = { ...model, status: "ready", revision: "b8f84f0" };
  renderSections(() => [useOcrSection()]);
  expect(await screen.findByText(/Prêt\..* Version b8f84f0\./)).toBeInTheDocument();
  expect(screen.queryByRole("button", { name: /Télécharger/ })).not.toBeInTheDocument();
});

it("dit pourquoi le modèle installé ne se charge pas, et propose de le retélécharger", async () => {
  const unsupported =
    "Lecture des images (OCR) : la version b8f84f0 du modèle PaddlePaddle/PP-OCRv6_small_rec_onnx n’est pas prise en charge par cette version d’Alfred (dictionnaire des caractères absent d’inference.yml). Une mise à jour d’Alfred est nécessaire.";
  model = { ...model, status: "damaged", damaged: unsupported };
  renderSections(() => [useOcrSection()]);
  expect(await screen.findByText(`${PURPOSE} ${unsupported}`)).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Télécharger à nouveau" })).toBeInTheDocument();
});
