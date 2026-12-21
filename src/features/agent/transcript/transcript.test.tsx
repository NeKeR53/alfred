import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render } from "../socle.test-helper";

const native = vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
  return { invoke: vi.fn() };
});
vi.mock("../../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../../lib/native")>()),
  invoke: native.invoke,
  onNativeEvent: vi.fn(() => () => undefined),
}));

import { ErrorBoundary, MentionText } from "socle-ui";
import { Markdown } from "socle-ui/markdown";
import { Activities } from "../Activities";
import { referencedLocalImages } from "../lib/chatImages";
import { mentionReferences } from "../lib/composerReferences";
import { type Conversation, type ConversationRuntime, noticeItem, type Turn } from "../model";
import { useAgents } from "../store";
import {
  CHAINED_TURN_GAP,
  ConversationQuestion,
  changedFilesOf,
  finalMessage,
  isLongChatText,
  producedFiles,
  producedImages,
  QUOTE_EVENT,
  Transcript,
  turnDelivery,
  turnSequences,
} from "../Transcript";
import { AgentQuestionCard } from "./AgentQuestionCard";
import { agentQuestion, withoutAgentQuestion } from "./agentQuestions";

const idle: ConversationRuntime = { status: "idle", approvals: [], questions: [], queued: [] };

function turn(id: string, patch: Partial<Turn> = {}): Turn {
  return {
    id,
    user: { text: `Demande ${id}`, attachments: [], contexts: [] },
    items: [{ kind: "message", id: `${id}-m`, content: `Réponse ${id}` }],
    status: "done",
    startedAt: 1_000,
    endedAt: 5_000,
    ...patch,
  };
}

function conversation(turns: Turn[], patch: Partial<Conversation> = {}): Conversation {
  return {
    id: "c1",
    title: "Factures",
    provider: "claude",
    cwd: "/espace",
    autonomy: "ask",
    createdAt: Date.UTC(2026, 10, 16, 9, 30),
    updatedAt: 0,
    archived: false,
    unread: false,
    started: true,
    turns,
    ...patch,
  };
}

/** Le relevé, puis la carte de question posée au-dessus de la saisie, comme dans la page Agent. */
function TranscriptAndQuestion(props: { conversation: Conversation; runtime: ConversationRuntime }) {
  return (
    <>
      <Transcript {...props} />
      <ConversationQuestion {...props} />
    </>
  );
}

const question = (json: string, fence = "alfred-question") => `Je dois savoir.\n\n\`\`\`${fence}\n${json}\n\`\`\``;

beforeEach(() => {
  native.invoke.mockReset();
  native.invoke.mockResolvedValue(undefined);
});
afterEach(() => vi.restoreAllMocks());

describe("question de l’agent", () => {
  it("retire le bloc final du texte et lit la question tant que rien n’est en attente", () => {
    const content = question('{"question":"Quel format ?","options":["PDF","Word"," "]}');
    expect(withoutAgentQuestion(content)).toBe("Je dois savoir.");
    const last = turn("t1", { items: [{ kind: "message", id: "m", content }] });
    expect(agentQuestion(conversation([last]), idle)).toEqual({ question: "Quel format ?", options: ["PDF", "Word"] });
    expect(agentQuestion(conversation([last]), { ...idle, status: "responding" })).toBeUndefined();
    expect(
      agentQuestion(conversation([last]), {
        ...idle,
        queued: [{ id: "q", message: { text: "x", attachments: [], contexts: [] } }],
      }),
    ).toBeUndefined();
    expect(agentQuestion(conversation([{ ...last, status: "error" }]), idle)).toBeUndefined();
  });

  it("lit la raison d’un choix, montrée sous lui dans la carte", () => {
    const content = question(
      '{"question":"À quoi sert la page ?","options":[{"label":"Suivre les builds (recommandé)","why":"Vous parlez d’échecs à surveiller."},"Lancer des builds",{"label":" "}]}',
    );
    const last = turn("t1", { items: [{ kind: "message", id: "m", content }] });
    const asked = agentQuestion(conversation([last]), idle);
    expect(asked).toEqual({
      question: "À quoi sert la page ?",
      options: ["Suivre les builds (recommandé)", "Lancer des builds"],
      reasons: { "Suivre les builds (recommandé)": "Vous parlez d’échecs à surveiller." },
    });
    render(<AgentQuestionCard question={asked} onAnswer={() => undefined} onRespond={() => undefined} />);
    expect(screen.getByText("Vous parlez d’échecs à surveiller.")).toBeTruthy();
  });

  it("lit aussi le bloc de OneApp et laisse un bloc invalide dans le texte", () => {
    expect(withoutAgentQuestion(question('{"question":"Oui ?"}', "oneapp-question"))).toBe("Je dois savoir.");
    const invalid = question("{pas du json}");
    expect(withoutAgentQuestion(invalid)).toBe(invalid);
  });
});

describe("présentation d’un tour", () => {
  it("donne la remise du message comme OneApp", () => {
    expect(turnDelivery(turn("t", { status: "running", items: [], delivery: "sending" })).status).toBe("sending");
    expect(turnDelivery(turn("t", { status: "running", items: [], delivery: "received" })).status).toBe("received");
    // Le modèle traite le message : envoyé, même avant sa première réponse.
    expect(turnDelivery(turn("t", { status: "running", items: [] })).status).toBe("sent");
    expect(turnDelivery(turn("t", { status: "running" })).status).toBe("sent");
    expect(turnDelivery(turn("t", { status: "error", items: [], undelivered: true })).status).toBe("failed");
    // Un avis d’Alfred n’est pas une réponse : un tour arrêté avant elle reste « interrompu ».
    const notice = noticeItem("Reprise impossible", "La session n’a pas pu être reprise.");
    expect(turnDelivery(turn("t", { status: "cancelled", items: [notice] })).status).toBe("cancelled");
    expect(turnDelivery(turn("t", { status: "cancelled", items: [] })).status).toBe("cancelled");
    expect(turnDelivery(turn("t", { status: "cancelled", items: [] })).status).toBe("cancelled");
  });

  it("garde sous le tour les images produites et les fichiers des outils", () => {
    const produced = turn("t", {
      items: [
        {
          kind: "activity",
          id: "a",
          activityKind: "tool",
          title: "Génération d’image",
          images: ["/tmp/a.png"],
          status: "completed",
        },
        {
          kind: "activity",
          id: "b",
          activityKind: "tool",
          title: "Lire",
          images: ["/tmp/lue.png"],
          files: ["/tmp/r.pdf"],
          status: "completed",
        },
      ],
    });
    expect(producedImages(produced)).toEqual(["/tmp/a.png"]);
    expect(producedFiles(produced)).toEqual(["/tmp/r.pdf"]);
  });

  it("découpe les tours en suites enchaînées et cumule leurs fichiers", () => {
    const sequences = turnSequences([
      turn("a", { startedAt: 0, endedAt: 10 }),
      turn("b", { startedAt: 10 + CHAINED_TURN_GAP, endedAt: 200_000 }),
      turn("c", { startedAt: 200_001 + CHAINED_TURN_GAP }),
    ]);
    expect(sequences.map((sequence) => sequence.map((item) => item.id))).toEqual([["a", "b"], ["c"]]);
    expect(
      changedFilesOf([
        turn("a", { changedFiles: ["x.md", "y.png"], changedLines: { "x.md": { added: 1, removed: 2 } } }),
        turn("b", { changedFiles: ["x.md", "y.png"], changedLines: { "x.md": { added: 3, removed: 0 } } }),
      ]),
    ).toEqual([
      { path: "x.md", added: 4, removed: 2 },
      { path: "y.png", added: null, removed: null },
    ]);
  });

  it("donne les lignes de chaque fichier modifié, ou rien quand elles sont inconnues", () => {
    expect(
      changedFilesOf(
        turn("t", { changedFiles: ["a.ts", "b.png"], changedLines: { "a.ts": { added: 3, removed: 1 } } }),
      ),
    ).toEqual([
      { path: "a.ts", added: 3, removed: 1 },
      { path: "b.png", added: null, removed: null },
    ]);
  });

  it("reconnaît un long message, le modèle et l’activité arrêtée", () => {
    expect(isLongChatText("a".repeat(2000))).toBe(true);
    expect(isLongChatText(Array(20).fill("l").join("\n"))).toBe(true);
    expect(isLongChatText("court\ntexte")).toBe(false);
  });

  it("trouve les images citées hors des images insérées et des blocs de code, 8 au plus", () => {
    const text = [
      "Voir `captures/avant.png` et captures/apres.jpg.",
      "![insérée](captures/inseree.png)",
      "```\ncode/ignoree.png\n```",
      ...Array.from({ length: 10 }, (_, index) => `img/${index}.png`),
    ].join("\n");
    const images = referencedLocalImages(text);
    expect(images.slice(0, 2)).toEqual(["captures/avant.png", "captures/apres.jpg"]);
    expect(images).not.toContain("captures/inseree.png");
    expect(images).not.toContain("code/ignoree.png");
    expect(images).toHaveLength(8);
  });

  it("place les références en pastilles à leur position, comme OneApp", () => {
    const references = mentionReferences([
      { id: "r2", name: "src/page.tsx", path: "/e/src/page.tsx", kind: "file", offset: 6 },
      { id: "r1", name: "publier", path: "/c/publier.md", kind: "command", offset: 0 },
      { name: "ancienne", path: "/c/ancienne.md", kind: "command" },
    ]);
    // Une référence sans position (message ancien) n’a pas de pastille ; le nom affiché est celui du fichier.
    expect(references.map(({ trigger, label, offset }) => ({ trigger, label, offset }))).toEqual([
      { trigger: "@", label: "page.tsx", offset: 6 },
      { trigger: "/", label: "publier", offset: 0 },
    ]);
    const { container } = render(<MentionText text=" puis  à relire" references={references} />);
    expect(container.textContent).toBe("/publier puis @page.tsx à relire");
  });
});

describe("relevé", () => {
  beforeEach(() => {
    useAgents.setState({
      retry: vi.fn(async () => undefined),
      send: vi.fn(async () => undefined),
      answerApproval: vi.fn(async () => undefined),
    });
  });

  it("donne tout le fil au relevé, qui s’ouvre en bas et monte le début quand on y remonte", () => {
    const turns = Array.from({ length: 60 }, (_, index) => turn(`t${index}`));
    render(<Transcript conversation={conversation(turns)} runtime={idle} />);
    // Un élément du relevé par tour : seuls les derniers sont montés, sans bouton ni paquets.
    expect(screen.getByText("Demande t59")).toBeInTheDocument();
    expect(screen.queryByText("Demande t0")).toBeNull();
    expect(screen.queryByRole("button", { name: /messages précédents/ })).toBeNull();
    const items = document.querySelectorAll("[data-transcript-item]");
    expect(items.length).toBeGreaterThan(1);
    expect(items.length).toBeLessThan(turns.length);
    // Remonté au début (zone de 600 px, jsdom ne mesure rien) : le premier tour est monté, le dernier le reste.
    const scroller = screen.getByRole("region", { name: "Conversation de Factures" });
    let top = 60 * 160 - 600;
    Object.defineProperty(scroller, "clientHeight", { configurable: true, value: 600 });
    Object.defineProperty(scroller, "scrollHeight", { configurable: true, value: 60 * 160 });
    Object.defineProperty(scroller, "scrollTop", {
      configurable: true,
      get: () => top,
      set: (value: number) => (top = value),
    });
    // En bas d'abord, puis un geste vers le haut : seul un défilement de l'utilisateur vers le haut décroche le suivi.
    fireEvent.scroll(scroller);
    fireEvent.wheel(scroller, { deltaY: -100 });
    top = 0;
    fireEvent.scroll(scroller);
    expect(screen.getByText("Demande t0")).toBeInTheDocument();
    expect(screen.getByText("Demande t59")).toBeInTheDocument();
  });

  it("un nouvel échange s’ajoute en bas d’un long fil sans en masquer aucun", () => {
    const turns = Array.from({ length: 61 }, (_, index) => turn(`t${index}`));
    const { rerender } = render(<Transcript conversation={conversation(turns.slice(0, 60))} runtime={idle} />);
    rerender(<Transcript conversation={conversation(turns)} runtime={idle} />);
    expect(screen.getByText("Demande t59")).toBeInTheDocument();
    expect(screen.getByText("Demande t60")).toBeInTheDocument();
  });

  it("montre l’en-tête avec le modèle, la remise, un long message en carte et les pastilles", async () => {
    const long = "x".repeat(2500);
    render(
      <Transcript
        conversation={conversation(
          [
            turn("t1", { user: { text: long, attachments: [], contexts: [] } }),
            turn("t2", {
              user: {
                text: " maintenant",
                attachments: [],
                contexts: [],
                references: [{ id: "r1", name: "publier", path: "/c/publier.md", kind: "command", offset: 0 }],
              },
            }),
          ],
          { model: "gpt-5", origin: { reference: "notes/page", title: "Notes" } },
        )}
        runtime={idle}
        context={{ modelLabel: "gpt-5" }}
      />,
    );
    // Ligne de contexte de ChatTranscript : le modèle s’ouvre en info-bulle au focus clavier.
    const header = screen.getByText(/^Depuis Notes · /);
    fireEvent.keyDown(document.body, { key: "Tab" });
    act(() => header.focus());
    expect(await screen.findByRole("tooltip")).toHaveTextContent("gpt-5");
    expect(screen.getByRole("button", { name: /^Voir Message · 2.500 caractères$/ })).toBeInTheDocument();
    const second = screen.getAllByRole("article", { name: "Vous" })[1];
    expect(second).toHaveTextContent("/publier maintenant");
    for (const message of screen.getAllByRole("article", { name: "Vous" }))
      expect(message).toHaveTextContent(/Envoyé · /);
  });

  it("un texte collé envoyé seul n’a pas de bulle : seule sa pièce est en pointillés pendant l’envoi", () => {
    const pasted = (id: string, delivery?: Turn["delivery"]) =>
      turn(id, {
        user: { text: "", attachments: [], contexts: [{ id: `${id}-p`, title: "Texte collé 1", text: "long" }] },
        ...(delivery ? { status: "running", items: [], delivery, endedAt: undefined } : {}),
      });
    render(<Transcript conversation={conversation([pasted("t1"), pasted("t2", "sending")])} runtime={idle} />);
    const [sent, sending] = screen.getAllByRole("article", { name: "Vous" }) as [HTMLElement, HTMLElement];
    for (const message of [sent, sending]) {
      expect(message.querySelector("[data-message-body]")).toBeNull();
      expect(within(message).getByRole("button", { name: /^Voir Texte collé 1 · / })).toBeInTheDocument();
    }
    expect(sending).toHaveAttribute("data-delivery", "sending");
    expect(sent).not.toHaveAttribute("data-delivery");
  });

  it("dit qui confie une mission, mène à son fil, et cache le compte rendu lu par Alfred (AP-46)", () => {
    const show = vi.fn(async () => undefined);
    useAgents.setState({ show });
    const mission = turn("mission-m1:1", {
      user: {
        text: "Lis les 10 derniers mails.",
        attachments: [],
        contexts: [{ id: "r", title: "Mission", text: "Règles", hidden: true }],
        mission: { task: "m1", coordinator: "alfred", from: "Alfred", to: "Mails" },
      },
      items: [
        {
          kind: "message",
          id: "m",
          content: 'Trois mails.\n\n```alfred-report\n{"status":"success","summary":"x"}\n```',
        },
      ],
    });
    render(<Transcript conversation={conversation([mission])} runtime={idle} />);
    expect(screen.getByRole("button", { name: /^Alfred → Mails · Consigne/ })).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByText("Lis les 10 derniers mails.")).toBeInTheDocument();
    expect(screen.getByText("Trois mails.")).toBeInTheDocument();
    expect(screen.queryByText(/success|Règles/)).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: "Ouvrir Alfred" }));
    expect(show).toHaveBeenCalledWith("alfred");
  });

  it("ne redessine pas la bulle d’un message relancé, comme OneApp", () => {
    render(
      <Transcript
        conversation={conversation([turn("t1", { status: "error" }), turn("t2", { retryOf: "t1" })])}
        runtime={idle}
      />,
    );
    expect(screen.getAllByText("Demande t1")).toHaveLength(1);
    expect(screen.queryByText("Demande t2")).not.toBeInTheDocument();
  });

  it("n’affiche l’arrêt qu’en bas de la conversation, comme OneApp", () => {
    const { unmount } = render(
      <Transcript conversation={conversation([turn("t1", { status: "cancelled" }), turn("t2")])} runtime={idle} />,
    );
    expect(screen.queryByText("Exécution arrêtée · Travail non terminé")).not.toBeInTheDocument();
    unmount();
    render(<Transcript conversation={conversation([turn("t1", { status: "cancelled" })])} runtime={idle} />);
    expect(screen.getByText("Exécution arrêtée · Travail non terminé")).toBeInTheDocument();
  });

  it("propose « Réessayer le message » sous l’erreur du dernier tour", () => {
    render(
      <Transcript
        conversation={conversation([turn("t1", { status: "error", error: "Session perdue" })])}
        runtime={idle}
      />,
    );
    fireEvent.click(screen.getByRole("button", { name: "Réessayer le message" }));
    expect(useAgents.getState().retry).toHaveBeenCalledWith("c1");
  });

  it("relance un message et repart d’ici depuis le message ou la réponse", () => {
    const resend = vi.fn(async () => undefined);
    const fork = vi.fn(async () => undefined);
    useAgents.setState({ resend, fork } as never);
    render(<Transcript conversation={conversation([turn("t1")])} runtime={idle} />);
    fireEvent.click(screen.getByRole("button", { name: "Relancer le message" }));
    expect(resend).toHaveBeenCalledWith("c1", "t1");
    const [fromUser, fromReply] = screen.getAllByRole("button", { name: "Repartir d'ici" });
    fireEvent.click(fromUser);
    expect(fork).toHaveBeenLastCalledWith("c1", "t1", "user");
    fireEvent.click(fromReply);
    expect(fork).toHaveBeenLastCalledWith("c1", "t1", "reply");
    useAgents.setState({ resend: undefined, fork: undefined } as never);
  });

  it("cite le passage sélectionné de la réponse, sinon toute la réponse", () => {
    const quoted = vi.fn();
    const listener = (event: Event) => quoted((event as CustomEvent).detail);
    window.addEventListener(QUOTE_EVENT, listener);
    render(<Transcript conversation={conversation([turn("t1")])} runtime={idle} />);
    const cite = screen.getByRole("button", { name: "Citer dans la réponse" });
    fireEvent.click(cite);
    expect(quoted).toHaveBeenLastCalledWith({ conversationId: "c1", text: "Réponse t1" });
    const answer = screen.getByText("Réponse t1");
    const range = document.createRange();
    range.setStart(answer.firstChild as Text, 0);
    range.setEnd(answer.firstChild as Text, 7);
    window.getSelection()?.removeAllRanges();
    window.getSelection()?.addRange(range);
    fireEvent.pointerDown(cite);
    fireEvent.click(cite);
    expect(quoted).toHaveBeenLastCalledWith({ conversationId: "c1", text: "Réponse" });
    window.removeEventListener(QUOTE_EVENT, listener);
  });

  it("pose la question au-dessus de la saisie, répond au chiffre et se replie", () => {
    const content = question('{"question":"Quel format ?","options":["PDF","Word"]}');
    render(
      <TranscriptAndQuestion
        conversation={conversation([turn("t1", { items: [{ kind: "message", id: "m", content }] })])}
        runtime={idle}
      />,
    );
    expect(screen.queryByText(/alfred-question/)).not.toBeInTheDocument();
    // ChoicePrompt : une carte nommée par la question, sous l’en-tête « Question de l’agent ».
    const card = screen.getByRole("region", { name: "Quel format ?" });
    expect(within(card).getByText(/^Question de l.agent$/)).toBeVisible();
    fireEvent.keyDown(within(card).getByRole("option", { name: /Word/ }), { key: "2" });
    expect(useAgents.getState().send).toHaveBeenCalledWith("c1", { text: "Word", attachments: [], contexts: [] });
    // Le cœur l’apprend : un choix de l’utilisateur accepte une maquette (`mockup_gate.rs`).
    expect(native.invoke).toHaveBeenCalledWith("agents.mockupGate.said", { conversation: "c1", text: "Word" });
    fireEvent.click(screen.getByRole("button", { name: "Replier la question" }));
    expect(screen.queryByRole("region", { name: "Quel format ?" })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: /Question de l’agent en attente/ }));
    expect(screen.getByRole("region", { name: "Quel format ?" })).toBeInTheDocument();
  });

  it("présente l’autorisation dans la même carte, options numérotées", () => {
    render(
      <TranscriptAndQuestion
        conversation={conversation([turn("t1", { status: "running", endedAt: undefined, items: [] })])}
        runtime={{
          ...idle,
          status: "responding",
          approvals: [
            {
              id: "a1",
              title: "Exécuter une commande",
              detail: "ls",
              options: [
                { id: "allow", label: "Autoriser", kind: "allow" },
                { id: "deny", label: "Refuser", kind: "deny" },
              ],
            },
          ],
        }}
      />,
    );
    const card = screen.getByRole("region", { name: "Exécuter une commande" });
    expect(within(card).getByText("Autorisation demandée")).toBeInTheDocument();
    expect(within(card).getByText("ls")).toBeInTheDocument();
    // Pas de réponse libre pour une autorisation.
    expect(within(card).queryByRole("button", { name: "Autre réponse…" })).toBeNull();
    fireEvent.keyDown(within(card).getAllByRole("option")[0], { key: "1" });
    expect(useAgents.getState().answerApproval).toHaveBeenCalledWith("c1", "a1", "allow");
    expect(screen.getByText("Autorisation requise")).toBeInTheDocument();
  });

  it("montre les images citées et les fichiers cités avec leurs actions", async () => {
    native.invoke.mockImplementation(async (command: string) =>
      command === "files.readImage" ? { dataUrl: "data:image/png;base64,iVBORw0KGgo=" } : undefined,
    );
    render(
      <Transcript
        conversation={conversation([
          turn("t1", { items: [{ kind: "message", id: "m", content: "Fait : sortie/graphe.png et `rapport.pdf`." }] }),
        ])}
        runtime={idle}
      />,
    );
    // ImageGallery : une liste « Images citées » ; la vignette lue s’agrandit d’un clic.
    const images = screen.getByRole("list", { name: "Images citées" });
    fireEvent.load(await within(images).findByRole("img", { name: "graphe.png" }));
    expect(await within(images).findByRole("button", { name: "Agrandir graphe.png" })).toBeInTheDocument();
    expect(native.invoke).toHaveBeenCalledWith("files.readImage", { path: "sortie/graphe.png", base: "/espace" });
    const files = screen.getByRole("region", { name: "Fichiers cités" });
    fireEvent.click(within(files).getByRole("button", { name: "Ouvrir rapport.pdf" }));
    await waitFor(() =>
      expect(native.invoke).toHaveBeenCalledWith("files.open", { path: "rapport.pdf", base: "/espace" }),
    );
    expect(within(files).getByRole("button", { name: "Enregistrer… une copie de rapport.pdf" })).toBeInTheDocument();
    expect(within(files).getByText("Aperçu")).toBeInTheDocument();
  });

  it("montre l’aperçu d’un classeur cité, lu sur place par le moteur Office de Socle", async () => {
    const { default: JSZip } = await import("jszip");
    const zip = new JSZip();
    const S = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    const R = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    zip.file("[Content_Types].xml", '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"/>');
    zip.file(
      "xl/workbook.xml",
      `<workbook xmlns="${S}" xmlns:r="${R}"><sheets><sheet name="Ventes" sheetId="1" r:id="rId1"/></sheets></workbook>`,
    );
    zip.file(
      "xl/_rels/workbook.xml.rels",
      `<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="${R}/worksheet" Target="worksheets/sheet1.xml"/></Relationships>`,
    );
    zip.file(
      "xl/worksheets/sheet1.xml",
      `<worksheet xmlns="${S}"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>Nord</t></is></c><c r="B1"><v>134</v></c></row></sheetData></worksheet>`,
    );
    const base64 = await zip.generateAsync({ type: "base64" });
    native.invoke.mockImplementation(async (command: string) => (command === "files.read" ? { base64 } : undefined));
    render(
      <Transcript
        conversation={conversation([
          turn("t1", { items: [{ kind: "message", id: "m", content: "Fait : `ventes.xlsx`." }] }),
        ])}
        runtime={idle}
      />,
    );
    const files = screen.getByRole("region", { name: "Fichiers cités" });
    fireEvent.click(within(files).getByText("Aperçu"));
    expect(await within(files).findByRole("cell", { name: "Nord" }, { timeout: 5000 })).toBeInTheDocument();
    expect(within(files).getByRole("cell", { name: "134" })).toBeInTheDocument();
    expect(within(files).getByRole("columnheader", { name: "B" })).toBeInTheDocument();
    expect(native.invoke).toHaveBeenCalledWith("files.read", expect.objectContaining({ path: "ventes.xlsx" }));
  });

  it("donne l’état d’une image jointe et permet de réessayer", async () => {
    native.invoke.mockRejectedValueOnce(new Error("absente"));
    native.invoke.mockResolvedValue({ dataUrl: "data:image/png;base64,iVBORw0KGgo=" });
    render(
      <Transcript
        conversation={conversation([
          turn("t1", {
            user: { text: "Regarde", attachments: [{ path: "/tmp/photo.png", name: "photo.png" }], contexts: [] },
          }),
        ])}
        runtime={idle}
      />,
    );
    const images = screen.getByRole("list", { name: "Images jointes" });
    expect(await within(images).findByText("Image indisponible")).toBeInTheDocument();
    fireEvent.click(within(images).getByRole("button", { name: "Réessayer photo.png" }));
    fireEvent.load(await within(images).findByRole("img", { name: "photo.png" }));
    expect(await within(images).findByRole("button", { name: "Agrandir photo.png" })).toBeInTheDocument();
  });

  it("détaille le bilan des modifications par fichier", () => {
    render(
      <Transcript
        conversation={conversation([
          turn("t1", {
            commit: "abc",
            changedFiles: ["src/a.ts", "img/b.png", "c.md", "d.md"],
            changedLines: { "src/a.ts": { added: 3, removed: 1 } },
          }),
        ])}
        runtime={idle}
      />,
    );
    const summary = screen.getByRole("region", { name: "Bilan des modifications" });
    expect(within(summary).getByText("4 fichiers de l’espace de travail modifiés")).toBeInTheDocument();
    expect(within(summary).getAllByText("—")).toHaveLength(2);
    expect(within(summary).getByRole("button", { name: "src/a.ts" })).toBeInTheDocument();
    fireEvent.click(within(summary).getByRole("button", { name: "Afficher 1 fichier de plus" }));
    expect(within(summary).getByRole("button", { name: "d.md" })).toBeInTheDocument();
  });

  it("deux tours enchaînés : un seul bilan, à la fin, qui regroupe leurs fichiers et les annule ensemble", async () => {
    const undoTurns = vi.fn(async () => undefined);
    useAgents.setState({ undoTurns } as never);
    render(
      <Transcript
        conversation={conversation([
          turn("t1", {
            startedAt: 1_000,
            endedAt: 5_000,
            snapshot: { before: "debut1", after: "fin1" },
            changedFiles: ["a.md", "b.md"],
            changedLines: { "a.md": { added: 2, removed: 1 }, "b.md": { added: 1, removed: 0 } },
          }),
          // Parti de la file dès la fin du précédent.
          turn("t2", {
            startedAt: 5_010,
            endedAt: 9_000,
            snapshot: { before: "debut2", after: "fin2" },
            changedFiles: ["a.md", "c.md"],
            changedLines: { "a.md": { added: 3, removed: 0 }, "c.md": { added: 4, removed: 4 } },
          }),
        ])}
        runtime={idle}
      />,
    );
    const summaries = screen.getAllByRole("region", { name: "Bilan des modifications" });
    expect(summaries).toHaveLength(1);
    const [summary] = summaries;
    // Sous la réponse du second tour, pas entre les deux messages.
    expect(
      screen.getByText("Réponse t2").compareDocumentPosition(summary) & Node.DOCUMENT_POSITION_FOLLOWING,
    ).toBeTruthy();
    expect(within(summary).getByText("3 fichiers de l’espace de travail modifiés")).toBeInTheDocument();
    expect(within(summary).getByText("+10")).toBeInTheDocument();
    expect(within(summary).getByText("−5")).toBeInTheDocument();
    fireEvent.click(within(summary).getByRole("button", { name: "Annuler cette modification" }));
    expect(await screen.findByText(/modifiés par ces messages reprennent leur état d’avant/)).toBeInTheDocument();
    expect(screen.getByText(/Rien n’est commité/)).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Annuler la modification" }));
    await waitFor(() => expect(undoTurns).toHaveBeenCalledWith("c1", ["t1", "t2"]));
  });

  it("dans un espace sans git, le bilan dit pourquoi le tour ne s’annule pas, sans action", () => {
    const reason = "L’espace de travail n’est pas un dépôt git : Alfred ne peut pas annuler ce que l’agent y modifie.";
    render(
      <Transcript
        conversation={conversation([
          turn("t1", {
            undoUnavailable: reason,
            items: [
              { kind: "activity", id: "a1", activityKind: "file", title: "Écrit page.tsx", status: "completed" },
              { kind: "message", id: "t1-m", content: "Réponse t1" },
            ],
          }),
          // Un tour sans outil n’a rien pu modifier : pas de bilan.
          turn("t2", { startedAt: 3_609_000, endedAt: 3_620_000, undoUnavailable: reason }),
        ])}
        runtime={idle}
      />,
    );
    const [summary, ...others] = screen.getAllByRole("region", { name: "Bilan des modifications" });
    expect(others).toHaveLength(0);
    expect(within(summary).getByRole("heading").textContent).toBe("Annulation impossible");
    expect(within(summary).getByText(reason)).toBeInTheDocument();
    expect(within(summary).queryByRole("button", { name: "Annuler cette modification" })).toBeNull();
  });

  it("pas de bilan tant que l’agent répond ou qu’un message attend, même pour le tour déjà fini de la suite", () => {
    const first = turn("t1", { startedAt: 1_000, endedAt: 5_000, commit: "c1", changedFiles: ["a.md"] });
    const view = render(
      <Transcript
        conversation={conversation([
          first,
          turn("t2", { startedAt: 5_010, endedAt: undefined, status: "running", items: [] }),
        ])}
        runtime={{ ...idle, status: "responding" }}
      />,
    );
    expect(screen.queryByRole("region", { name: "Bilan des modifications" })).toBeNull();
    // Le second tour est fini, mais un troisième message attend dans la file.
    view.rerender(
      <Transcript
        conversation={conversation([first, turn("t2", { startedAt: 5_010, endedAt: 9_000 })])}
        runtime={{ ...idle, queued: [{ id: "q", message: { text: "Puis", attachments: [], contexts: [] } }] }}
      />,
    );
    expect(screen.queryByRole("region", { name: "Bilan des modifications" })).toBeNull();
    expect(screen.queryByText("Exécution arrêtée · Travail non terminé")).toBeNull();
  });

  it("une conversation rouverte montre un bilan à la fin de chaque suite", () => {
    render(
      <Transcript
        conversation={conversation([
          turn("t1", { startedAt: 1_000, endedAt: 5_000, commit: "c1", changedFiles: ["a.md"] }),
          turn("t2", { startedAt: 6_000, endedAt: 9_000 }),
          // Une heure plus tard : une autre suite.
          turn("t3", { startedAt: 3_609_000, endedAt: 3_620_000, commit: "c3", changedFiles: ["b.md", "c.md"] }),
          turn("t4", { startedAt: 3_621_000, endedAt: 3_630_000, commit: "c4", changedFiles: ["c.md"] }),
        ])}
        runtime={idle}
      />,
    );
    const summaries = screen.getAllByRole("region", { name: "Bilan des modifications" });
    expect(summaries.map((summary) => within(summary).getByRole("heading").textContent)).toEqual([
      "1 fichier de l’espace de travail modifié",
      "2 fichiers de l’espace de travail modifiés",
    ]);
    const follows = (text: string, node: Element) =>
      Boolean(screen.getByText(text).compareDocumentPosition(node) & Node.DOCUMENT_POSITION_FOLLOWING);
    expect(follows("Réponse t2", summaries[0]) && !follows("Demande t3", summaries[0])).toBe(true);
    expect(follows("Réponse t4", summaries[1])).toBe(true);
  });
});

describe("activités", () => {
  it("un lien de vue d’une réponse ouvre son élément à droite de la conversation, sans appel au cœur", async () => {
    const content =
      'Vos présentations :\n\n- [Bilan T4](<vue:presentations/apercu#bilan {"fichier":"f_1"}>)\n- [Plan (v2)](<vue:presentations/apercu#plan {"fichier":"f_2","titre":"Plan (v2)"}>)';
    const shown = conversation([turn("t1", { items: [{ kind: "message", id: "m", content }] })]);
    useAgents.setState({ loaded: { c1: shown }, activeId: "c1" });
    render(<Transcript conversation={shown} runtime={idle} />);
    expect(screen.queryByText(/vue:/)).toBeNull();
    native.invoke.mockClear();
    fireEvent.click(await screen.findByText("Plan (v2)"));
    await waitFor(() =>
      expect(useAgents.getState().loaded.c1?.views).toMatchObject([
        { key: "plan", view: "presentations/apercu", title: "Plan (v2)", data: { fichier: "f_2", titre: "Plan (v2)" } },
      ]),
    );
    expect(native.invoke.mock.calls.filter(([command]) => /view|agentModules|files\./.test(command))).toEqual([]);
  });

  it("rend cliquables les fichiers lus ou modifiés et les titres « Read {chemin} »", () => {
    const open = vi.fn();
    render(
      <Activities
        onOpenFile={open}
        activities={[
          {
            kind: "activity",
            id: "a",
            activityKind: "file",
            title: "Fichiers",
            actions: [{ type: "edit", path: "src/page.tsx", added: 2, removed: 1 }],
            status: "completed",
          },
          { kind: "activity", id: "b", activityKind: "tool", title: "Read notes/plan.md", status: "completed" },
          { kind: "activity", id: "c", activityKind: "command", title: "ls", status: "cancelled" as never },
        ]}
      />,
    );
    // Une seule ligne repliée (D-390) : le nombre d’appels, puis, dépliée, une ligne par appel.
    const summary = screen.getByRole("button", { name: "3 outils exécutés · 1 arrêté" });
    expect(summary).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(summary);
    // Les chemins s’ouvrent d’un clic (onObjectPress) ; la commande arrêtée le dit.
    fireEvent.click(screen.getByRole("button", { name: /^page\.tsx/ }));
    expect(open).toHaveBeenCalledWith("src/page.tsx");
    fireEvent.click(screen.getByRole("button", { name: "notes/plan.md" }));
    expect(open).toHaveBeenCalledWith("notes/plan.md");
    expect(screen.getByText("Arrêté")).toBeInTheDocument();
  });
});

describe("outils groupés", () => {
  it("les appels qui se suivent forment une ligne repliée qui compte les appels et ceux en cours, à jour en direct", () => {
    const tool = (id: string, status: string) =>
      ({ kind: "activity", id, activityKind: "command", title: `Exécuté commande ${id}`, status }) as never;
    const { rerender } = render(<Activities activities={[tool("a", "completed"), tool("b", "running")]} />);
    const line = screen.getByRole("button", { name: "2 outils · 1 en cours" });
    // Une icône par type d’outil appelé, avant le résumé (D-394) : ici, la console.
    expect(line.querySelectorAll("[data-activity-kinds] svg")).toHaveLength(1);
    // Repliée même pendant le travail : les lignes ne s’affichent pas ; pas de roue, le texte dit ce qui tourne (D-391).
    expect(line).toHaveAttribute("aria-expanded", "false");
    expect(line.querySelector("[data-spinner]")).toBeNull();
    expect(screen.queryByText("commande a")).toBeNull();
    rerender(<Activities activities={[tool("a", "completed"), tool("b", "running"), tool("c", "running")]} />);
    expect(screen.getByRole("button", { name: "3 outils · 2 en cours" })).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(screen.getByRole("button", { name: "3 outils · 2 en cours" }));
    expect(screen.getByText("commande a")).toBeInTheDocument();
    expect(screen.getByText("commande c")).toBeInTheDocument();
    // Dépliée : un outil en cours garde son icône, sans roue ; « En cours » est lu.
    expect(document.querySelector("[data-spinner]")).toBeNull();
    expect(screen.getAllByText("En cours")).toHaveLength(2);
    rerender(<Activities activities={[tool("a", "completed"), tool("b", "completed"), tool("c", "completed")]} />);
    expect(screen.getByRole("button", { name: "3 outils exécutés" })).toBeInTheDocument();
  });

  it("repliée, aucun appel ne se voit, même en échec : le résumé compte l’échec (D-471)", () => {
    const tool = (id: string, status: string) =>
      ({ kind: "activity", id, activityKind: "command", title: `Exécuté commande ${id}`, status }) as never;
    render(<Activities activities={[tool("a", "completed"), tool("b", "failed")]} />);
    const line = screen.getByRole("button", { name: "2 outils exécutés · 1 en échec" });
    expect(screen.queryByText("commande b")).toBeNull();
    expect(screen.queryByText("Échec")).toBeNull();
    fireEvent.click(line);
    expect(screen.getByText("commande b")).toBeInTheDocument();
    expect(screen.getByText("Échec")).toBeInTheDocument();
    fireEvent.click(line);
    expect(screen.queryByText("commande b")).toBeNull();
  });
});

describe("outil seul", () => {
  it("un outil isolé entre deux messages est une ligne repliée : sa commande ne se voit qu’une fois dépliée", () => {
    render(
      <Transcript
        conversation={conversation([
          turn("t1", {
            status: "running",
            endedAt: undefined,
            items: [
              { kind: "message", id: "m1", content: "Je lance les tests." },
              { kind: "activity", id: "a1", activityKind: "command", title: "Exécuté npm test", status: "running" },
              { kind: "message", id: "m2", content: "Ils tournent." },
            ],
          }),
        ])}
        runtime={{ ...idle, status: "responding" }}
      />,
    );
    const line = screen.getByRole("button", { name: "1 outil · 1 en cours" });
    expect(line).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByText("npm test")).toBeNull();
    fireEvent.click(line);
    expect(screen.getByText("npm test")).toBeInTheDocument();
  });
});

describe("pièces d’un outil", () => {
  it("montre les images produites dans la sortie de l’outil, sous son texte", async () => {
    render(
      <Activities
        activities={[
          {
            kind: "activity",
            id: "g",
            activityKind: "tool",
            title: "Génération d’image",
            status: "completed",
            content: "Image prête.",
            images: ["data:image/png;base64,iVBORw0KGgo="],
          },
        ]}
      />,
    );
    // Un outil seul est aussi une ligne repliée (D-391) ; dépliée, sa ligne s’ouvre (option attachments) sur le texte
    // puis la galerie de l’outil.
    fireEvent.click(screen.getByRole("button", { name: "1 outil exécuté" }));
    fireEvent.click(screen.getByRole("button", { name: /Génération d’image/ }));
    expect(await screen.findByText("Image prête.")).toBeInTheDocument();
    expect(screen.getByRole("list", { name: "Images de Génération d’image" })).toBeInTheDocument();
  });
});

describe("Markdown", () => {
  it("copie un bloc de code et laisse un schéma au rendu propre", async () => {
    const writeText = vi.fn(async () => undefined);
    Object.assign(navigator, { clipboard: { writeText } });
    render(
      <Markdown renderCode={(language, text) => (language === "mermaid" ? <p>Schéma : {text.trim()}</p> : undefined)}>
        {"```ts\nconst a = 1;\n```\n\n```mermaid\ngraph TD\n```"}
      </Markdown>,
    );
    await act(async () => fireEvent.click(screen.getByRole("button", { name: "Copier le bloc" })));
    expect(writeText).toHaveBeenCalledWith("const a = 1;");
    expect(screen.getByText("Schéma : graph TD")).toBeInTheDocument();
  });
});

describe("parité avec OneApp", () => {
  beforeEach(() => {
    useAgents.setState({
      retry: vi.fn(async () => undefined),
      send: vi.fn(async () => undefined),
      answerApproval: vi.fn(async () => undefined),
    });
  });

  const activity = (id: string, patch: Record<string, unknown> = {}) =>
    ({ kind: "activity", id, activityKind: "tool", title: `Outil ${id}`, status: "completed", ...patch }) as never;

  it("lit la commande dans le titre et montre son détail, quel que soit le genre de l’activité", () => {
    render(
      <Activities
        activities={[
          activity("a", { activityKind: "command", title: "Commande", detail: "git status --short" }),
          activity("b", { activityKind: "command", title: "Commande", detail: '{"command":"ls -la"}' }),
          activity("c", { activityKind: "search", title: "Recherche web", detail: "météo Lyon" }),
          activity("d", {
            activityKind: "file",
            title: "Fichiers",
            actions: [{ type: "edit", path: "a.ts", added: 2, removed: 1 }],
          }),
        ]}
      />,
    );
    // Plus de 3 outils : un résumé repliable (ActivityGroup), replié quand rien ne tourne.
    const summary = screen.getByRole("button", { name: /^4 outils exécutés/ });
    expect(summary).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(summary);
    expect(screen.getAllByText("Exécuté")).toHaveLength(2);
    expect(screen.getByText("git status --short")).toBeInTheDocument();
    expect(screen.getByText("ls -la")).toBeInTheDocument();
    // Le détail d’une recherche web s’ouvre comme celui d’un outil.
    const search = screen.getByRole("button", { name: /Recherche web/ });
    fireEvent.click(search);
    expect(search).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByText("météo Lyon")).toBeInTheDocument();
    // Les lignes d’une modification restent du texte, sans chemin à ouvrir.
    expect(screen.getByText("a.ts +2 −1")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "a.ts" })).toBeNull();
  });

  it("résume un tour sans outil par « 0 outils appelés » et mesure le temps écoulé à la seconde", () => {
    render(<Transcript conversation={conversation([turn("t1")])} runtime={idle} />);
    expect(screen.getByText("A travaillé pendant 4 s · 0 outils appelés")).toBeInTheDocument();
    // Pendant le travail, l’étape et le temps écoulé (WorkStatus), à la seconde.
    vi.useFakeTimers({ now: 10_000 });
    render(
      <Transcript
        conversation={conversation([
          turn("t2", { status: "running", endedAt: undefined, startedAt: 10_000 - 3_723_000, items: [] }),
        ])}
        runtime={{ ...idle, status: "responding" }}
      />,
    );
    expect(screen.getByText("Travail en cours")).toBeInTheDocument();
    expect(screen.getByRole("timer")).toHaveTextContent("1 h 2 min 3 s");
    // Le travail en cours compte les appels d’outils du tour (budget : 10 pour une correction, 30 pour une page).
    const done = (id: string) =>
      ({ kind: "activity", id, activityKind: "command", title: "Commande", status: "completed" }) as const;
    render(
      <Transcript
        conversation={conversation([
          turn("t3", { status: "running", endedAt: undefined, startedAt: 9_000, items: [done("a"), done("b")] }),
        ])}
        runtime={{ ...idle, status: "responding" }}
      />,
    );
    expect(screen.getByText("Travail en cours · 2 appels d’outils")).toBeInTheDocument();
    vi.useRealTimers();
  });

  it("garde visible la dernière réponse d’un tour terminé, même suivie d’activités", () => {
    const done = turn("t1", {
      items: [
        { kind: "message", id: "m1", content: "Je regarde." },
        activity("a1"),
        { kind: "message", id: "m2", content: "C’est corrigé." },
        activity("a2"),
      ],
    });
    expect(finalMessage(done)?.id).toBe("m2");
    render(<Transcript conversation={conversation([done])} runtime={idle} />);
    const final = screen.getByText("C’est corrigé.");
    expect(final.closest("details")).toBeNull();
    // Le reste du tour, activités d’avant et d’après réunies, se replie derrière le résumé.
    expect(screen.getByRole("button", { name: "A travaillé pendant 4 s · 2 outils appelés" })).toHaveAttribute(
      "aria-expanded",
      "false",
    );
  });

  it("montre tout le travail d’un tour arrêté ou en erreur, sans le replier ni le résumer", () => {
    render(
      <Transcript
        conversation={conversation([
          turn("t1", {
            status: "error",
            error: "Session perdue",
            items: [
              activity("a1", { title: "Image de l’agent", images: ["data:image/png;base64,iVBORw0KGgo="] }),
              { kind: "message", id: "m", content: "Presque fini." },
            ],
          }),
        ])}
        runtime={idle}
      />,
    );
    expect(screen.queryByText(/A travaillé pendant/)).not.toBeInTheDocument();
    expect(screen.getByText("Presque fini.").closest("details")).toBeNull();
    expect(screen.queryByRole("region", { name: "Images du tour" })).not.toBeInTheDocument();
    expect(screen.getByText("Session perdue")).toBeInTheDocument();
  });

  it("nomme la conversation comme OneApp, la ramène en bas à chaque envoi et à l’ouverture d’une autre", () => {
    const { rerender } = render(<Transcript conversation={conversation([turn("t1")])} runtime={idle} />);
    const scroller = screen.getByRole("region", { name: "Conversation de Factures" });
    Object.defineProperty(scroller, "scrollHeight", { configurable: true, value: 1000 });
    Object.defineProperty(scroller, "clientHeight", { configurable: true, value: 100 });
    // Remonté (molette, puis défilement : seul un geste décroche le suivi, D-397), l’utilisateur n’est pas ramené en
    // bas par la suite de la réponse… (la vue part du bas, comme dans un navigateur)
    scroller.scrollTop = 1000;
    fireEvent.scroll(scroller);
    fireEvent.wheel(scroller, { deltaY: -100 });
    scroller.scrollTop = 0;
    fireEvent.scroll(scroller);
    rerender(<Transcript conversation={conversation([turn("t1", { endedAt: 6_000 })])} runtime={idle} />);
    expect(scroller.scrollTop).toBe(0);
    // … mais un envoi de sa part l’y ramène (`followKey` de `ChatTranscript`)…
    act(() => useAgents.setState({ follow: { c1: 1 } } as never));
    expect(scroller.scrollTop).toBe(1000);
    // … comme l’ouverture d’une autre conversation, qui part du bas.
    scroller.scrollTop = 1000;
    fireEvent.scroll(scroller);
    fireEvent.wheel(scroller, { deltaY: -100 });
    scroller.scrollTop = 0;
    fireEvent.scroll(scroller);
    rerender(<Transcript conversation={conversation([turn("t1")], { id: "c2" })} runtime={idle} />);
    expect(scroller.scrollTop).toBe(1000);
    act(() => useAgents.setState({ follow: undefined } as never));
  });

  it("annonce la fin de la réponse, une fois la conversation au repos", () => {
    const running = turn("t1", { status: "running", endedAt: undefined });
    const { rerender } = render(
      <Transcript conversation={conversation([running])} runtime={{ ...idle, status: "responding" }} />,
    );
    expect(screen.queryByText("Réponse terminée")).not.toBeInTheDocument();
    rerender(<Transcript conversation={conversation([turn("t1")])} runtime={idle} />);
    expect(screen.getByText("Réponse terminée")).toBeInTheDocument();
  });

  it("laisse la page poser la question dans son pied, au-dessus de la saisie", () => {
    const content = question('{"question":"Quel format ?","options":["PDF"]}');
    const value = conversation([turn("t1", { items: [{ kind: "message", id: "m", content }] })]);
    render(<TranscriptAndQuestion conversation={value} runtime={idle} />);
    // Le relevé ne pose pas la question : une seule carte, celle du pied.
    expect(
      within(screen.getByRole("region", { name: "Conversation de Factures" })).queryByRole("region", {
        name: "Quel format ?",
      }),
    ).toBeNull();
    // « Autre réponse… » ouvre un champ dans la carte ; Entrée envoie le texte saisi.
    const card = screen.getByRole("region", { name: "Quel format ?" });
    fireEvent.click(within(card).getByRole("button", { name: "Autre réponse…" }));
    const field = within(card).getByRole("textbox");
    fireEvent.change(field, { target: { value: "Markdown" } });
    fireEvent.keyDown(field, { key: "Enter" });
    expect(useAgents.getState().send).toHaveBeenCalledWith("c1", { text: "Markdown", attachments: [], contexts: [] });
  });

  it("rend le Markdown d’un agent comme OneApp : intertitres, fichiers, liens web seuls, sans HTML", async () => {
    native.invoke.mockResolvedValue(undefined);
    render(
      <Transcript
        conversation={conversation([
          turn("t1", {
            items: [
              {
                kind: "message",
                id: "m",
                content:
                  "# Bilan\n\nVoir [le plan](notes/plan.md), [le site](https://exemple.fr) et [ceci](javascript:alert(1)).\n\n<b>gras</b>\n\n| a | b |\n| - | - |\n| 1 | 2 |",
              },
            ],
          }),
        ])}
        runtime={idle}
      />,
    );
    expect(screen.getByRole("heading", { level: 3, name: "Bilan" })).toBeInTheDocument();
    const file = screen.getByRole("link", { name: "le plan" });
    fireEvent.click(file);
    await waitFor(() =>
      expect(native.invoke).toHaveBeenCalledWith("files.open", { path: "notes/plan.md", base: "/espace" }),
    );
    expect(screen.getByRole("link", { name: /^le site/ })).toHaveAttribute("target", "_blank");
    expect(screen.queryByRole("link", { name: "ceci" })).not.toBeInTheDocument();
    expect(screen.getByText(/et ceci\./)).toBeInTheDocument();
    expect(screen.queryByText(/<b>/)).not.toBeInTheDocument();
    expect(screen.getByRole("region", { name: "Tableau" })).toHaveAttribute("tabindex", "0");
  });
});

function Boom(): never {
  throw new Error("rendu");
}

describe("limite d’erreur", () => {
  it("garde l’erreur de rendu dans la conversation et se réinitialise", () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined);
    const { rerender } = render(
      <ErrorBoundary resetKey="a">
        <Boom />
      </ErrorBoundary>,
    );
    expect(screen.getByText("Cette vue ne peut pas être affichée.")).toBeInTheDocument();
    rerender(
      <ErrorBoundary resetKey="b">
        <p>Conversation</p>
      </ErrorBoundary>,
    );
    expect(screen.getByText("Conversation")).toBeInTheDocument();
  });
});

describe("en-tête d’une reprise", () => {
  it("indique la conversation d’origine", () => {
    render(
      <Transcript
        conversation={{ ...conversation([turn("t1")]), forkedFrom: { id: "c0", title: "Factures" } } as Conversation}
        runtime={idle}
        context={{ modelLabel: "gpt-5" }}
      />,
    );
    expect(screen.getByText(/^Depuis Factures · /)).toBeInTheDocument();
  });
});
