/** Images d’un message, par le vrai `Markdown` de socle-ui : chaque écriture d’un chemin, surtout ceux de Windows. */
import { fireEvent, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render } from "../socle.test-helper";

const native = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("../../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../../lib/native")>()),
  invoke: native.invoke,
}));

import { prepareAttachments } from "../files";
import { linkAgentFiles } from "../lib/agentFileLinks";
import { loadConversationImage, referencedLocalImages } from "../lib/chatImages";
import { referencedLocalFiles } from "../lib/conversationFileKinds";
import { AgentMarkdown } from "./AgentMarkdown";
import { ConversationImages } from "./ConversationImages";
import { ConversationResourcesContext } from "./resources";

const PIXEL = "data:image/png;base64,iVBORw0KGgo=";
let folder = 0;

/** Un dossier de travail par essai : les images lues restent en mémoire, par dossier. */
function show(children: React.ReactNode) {
  const cwd = `C:\\projet-${++folder}`;
  const loadImage = (reference: string) => loadConversationImage(cwd, reference);
  render(<ConversationResourcesContext value={{ cwd, loadImage }}>{children}</ConversationResourcesContext>);
  return cwd;
}
const message = (text: string) => show(<AgentMarkdown text={text} cwd="" />);

beforeEach(() => {
  native.invoke.mockReset();
  native.invoke.mockResolvedValue({ dataUrl: PIXEL });
});
afterEach(() => vi.unstubAllGlobals());

describe("image écrite dans un message", () => {
  it.each([
    ["barres inverses", String.raw`C:\Users\a\x.png`],
    ["barres obliques", "C:/Users/a/x.png"],
    ["adresse file", "file:///C:/Users/a/x.png"],
    ["adresse file à barres inverses", String.raw`file:///C:\Users\a\_x.png`],
    ["adresse file encodée", "file:///C:/Users/Jean%20Paul/x%20(1).png"],
    ["partage réseau", String.raw`\\serveur\partage\x.png`],
    ["espace", String.raw`C:\Users\Jean Paul\x 1.png`],
    ["espace, sous Mac", "/Users/Jean Paul/x.png"],
    ["accents", String.raw`C:\Users\Hélène\Été\façade.png`],
    ["parenthèses", String.raw`C:\Program Files (x86)\x (1).png`],
    ["parenthèse, sous Mac", "/Users/a/x (1).png"],
    ["signe après une barre", String.raw`C:\Users\_a\-b\(c)\x.png`],
    ["pour cent", String.raw`C:\Users\a\100% fait.png`],
    ["relatif", "images/x.png"],
    ["relatif à barres inverses", String.raw`images\x.png`],
    ["relatif avec espace", "./mes images/x.png"],
  ])("%s", async (_, path) => {
    const cwd = message(`Voici ![Plan](${path}) et la suite.`);
    fireEvent.load(await screen.findByRole("img", { name: "Plan" }));
    expect(screen.getByRole("img", { name: "Plan" })).toHaveAttribute("src", PIXEL);
    expect(native.invoke.mock.calls).toEqual([["files.readImage", { path, base: cwd }]]);
    expect(screen.queryByRole("link")).not.toBeInTheDocument();
    expect(screen.getByText(/et la suite/)).toBeInTheDocument();
    // Insérée : elle n’est pas montrée une seconde fois sous le message.
    expect(referencedLocalImages(`Voici ![Plan](${path}).`)).toEqual([]);
  });

  it("décode un %20, réduit des barres doublées, et lit chevrons et titre", async () => {
    const jean = String.raw`C:\Users\Jean Paul\x.png`;
    for (const [written, path] of [
      ["C:/Users/Jean%20Paul/x.png", "C:/Users/Jean Paul/x.png"],
      [String.raw`C:\\Users\\Jean Paul\\x.png`, jean],
      [String.raw`\\\\serveur\\partage\\x.png`, String.raw`\\serveur\partage\x.png`],
      [`<${jean}>`, jean],
      [`${jean} "Le plan (v2)"`, jean],
      [String.raw`/Users/a/x\_1.png`, "/Users/a/x_1.png"],
    ]) {
      native.invoke.mockClear();
      const cwd = message(`![Plan](${written})`);
      await waitFor(() => expect(native.invoke).toHaveBeenCalledWith("files.readImage", { path, base: cwd }));
    }
  });

  it("montre plusieurs images d’une ligne, et une image dans un lien", async () => {
    message(
      String.raw`![A](C:\a b\1.png) puis ![B](images/2.png) (voir y) [![C](D:\3.png)](https://exemple.fr) et notes.md`,
    );
    for (const name of ["A", "B", "C"]) expect(await screen.findByRole("img", { name })).toBeInTheDocument();
    expect(native.invoke.mock.calls.map((call) => call[1].path)).toEqual([
      String.raw`C:\a b\1.png`,
      "images/2.png",
      String.raw`D:\3.png`,
    ]);
    expect(screen.getByRole("link", { name: "notes.md" })).toBeInTheDocument();
  });

  it("montre une image en ligne sans rien lire", async () => {
    message(`![Plan](${PIXEL})`);
    expect(await screen.findByRole("img", { name: "Plan" })).toHaveAttribute("src", PIXEL);
    expect(native.invoke).not.toHaveBeenCalled();
  });

  it("ne charge rien d’une adresse interdite, et le dit pour une image en ligne refusée", () => {
    message(
      "![Un](javascript:alert(1)) ![Deux](vbscript:x.png) ![Trois](data:text/html;base64,AAAA) ![Quatre](data:image/svg+xml;base64,AAAA) [lien](javascript:alert(1))",
    );
    expect(screen.queryByRole("img")).not.toBeInTheDocument();
    expect(document.querySelector("img, [href^=javascript]")).toBeNull();
    expect(screen.getByText("Quatre · Image indisponible")).toBeInTheDocument();
    expect(native.invoke).not.toHaveBeenCalled();
  });

  it("laisse le code et les adresses web tels quels", () => {
    const code = "`![a](C:\\x.png)`";
    expect(linkAgentFiles(code)).toBe(code);
    const block = "```\n![a](C:\\x.png)\n```";
    expect(linkAgentFiles(block)).toBe(block);
    for (const image of ["![a](https://exemple.fr/x.png)", '![a](https://exemple.fr/x.png "t")', "![a](javascript:x)"])
      expect(linkAgentFiles(image)).toBe(image);
    // Pas encore fermée, pendant l’écriture.
    expect(() => linkAgentFiles("![a](C:\\Users\\Je")).not.toThrow();
  });

  it("dit pourquoi une image ne s’affiche pas", async () => {
    native.invoke.mockRejectedValue(new Error(String.raw`Image introuvable : C:\x.png`));
    message(String.raw`![Plan](C:\x.png)`);
    expect(await screen.findByText("Image indisponible")).toBeInTheDocument();
    expect(screen.getByText(String.raw`Image introuvable : C:\x.png`)).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Réessayer Plan" })).toBeInTheDocument();
  });
});

it("montre les images que Codex a créées ou lues, par leur chemin Windows", async () => {
  const images = [
    String.raw`C:\Users\Jean Paul\.codex\generated_images\i 1.png`,
    String.raw`\\?\C:\Users\a\i2.png`,
    "C:/Users/a/i3.png",
  ];
  const cwd = show(<ConversationImages images={images} label="Images du tour" />);
  for (const [index, name] of ["i 1.png", "i2.png", "i3.png"].entries()) {
    expect(await screen.findByRole("img", { name })).toHaveAttribute("src", PIXEL);
    expect(native.invoke).toHaveBeenCalledWith("files.readImage", { path: images[index], base: cwd });
  }
});

it("cite une seule fois les fichiers d’une image dont le chemin a une espace", () => {
  expect(referencedLocalFiles(String.raw`![Plan](C:\Users\Jean Paul\plan.svg)`)).toEqual([
    String.raw`C:\Users\Jean Paul\plan.svg`,
  ]);
  expect(referencedLocalImages("Voir `C:\\Users\\Jean Paul\\x.png`.")).toEqual([String.raw`C:\Users\Jean Paul\x.png`]);
});

it("fait la vignette d’une image jointe par son chemin sans passer par `fetch`, refusé par la fenêtre", async () => {
  const fetch = vi.fn(() => Promise.reject(new TypeError("Failed to fetch")));
  const bitmap = vi.fn(async (_: Blob) => ({ width: 10, height: 10, close: () => undefined }));
  vi.stubGlobal("fetch", fetch);
  vi.stubGlobal("createImageBitmap", bitmap);
  const context = vi
    .spyOn(HTMLCanvasElement.prototype, "getContext")
    .mockReturnValue({ drawImage: () => undefined } as never);
  const url = vi.spyOn(HTMLCanvasElement.prototype, "toDataURL").mockReturnValue(PIXEL);
  const path = String.raw`C:\Users\Jean Paul\photo.png`;
  expect(await prepareAttachments([{ path, name: "photo.png" }])).toEqual([
    { path, name: "photo.png", preview: PIXEL },
  ]);
  expect(bitmap.mock.calls[0][0]).toMatchObject({ size: 8, type: "image/png" });
  expect(fetch).not.toHaveBeenCalled();
  context.mockRestore();
  url.mockRestore();
});
