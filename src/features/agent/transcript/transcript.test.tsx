import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render } from "../socle.test-helper";

const native = vi.hoisted(() => {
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
import { QUOTE_EVENT } from "../composerIncoming";
import { referencedLocalImages } from "../lib/chatImages";
import { mentionReferences } from "../lib/composerReferences";
import { type Conversation, type ConversationRuntime, noticeItem, type Turn } from "../model";
import { useAgents } from "../store";
import { ConversationQuestion, finalMessage, isLongChatText, Transcript, turnDelivery } from "../Transcript";
import { AgentQuestionCard } from "./AgentQuestionCard";
import { agentQuestion, withoutAgentQuestion } from "./agentQuestions";
import { FILES_KEPT_MS, latestFiles, latestFilesUntil, producedFiles, producedImages } from "./turnFiles";

const idle: ConversationRuntime = { status: "idle", approvals: [], queued: [] };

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

describe("suivi parti (AP-181)", () => {
  const watch = (id: string) => ({ text: `Relance automatique ${id}`, attachments: [], contexts: [] });

  it("montre la réponse de l’agent, sans la bulle ni le repère du suivi, même perdu", () => {
    const turns = [turn("t1"), turn("watch:w1", { user: watch("w1") }), turn("watch:lost-w2", { user: watch("w2") })];
    render(<Transcript conversation={conversation(turns)} runtime={idle} />);
    expect(screen.getAllByText("Demande t1").length).toBeGreaterThan(0);
    expect(screen.getByText("Réponse watch:w1")).toBeTruthy();
    expect(screen.getByText("Réponse watch:lost-w2")).toBeTruthy();
    expect(document.body.innerHTML).not.toContain("Relance automatique");
  });

  it("ne montre pas un suivi qui part ; un message de l’utilisateur qui part se voit", () => {
    const queued = [
      { id: "watch:w3", message: watch("w3"), sending: true },
      { id: "q1", message: { text: "Et la suite ?", attachments: [], contexts: [] }, sending: true },
    ];
    render(<Transcript conversation={conversation([turn("t1")])} runtime={{ ...idle, queued }} />);
    expect(screen.getByText("Et la suite ?")).toBeTruthy();
    expect(document.body.innerHTML).not.toContain("Relance automatique");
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

  it("pose la question sur la saisie : deux choix courts sur une ligne, un clic répond", () => {
    const content = question('{"question":"Quel format ?","options":["PDF","Word"]}');
    render(
      <TranscriptAndQuestion
        conversation={conversation([turn("t1", { items: [{ kind: "message", id: "m", content }] })])}
        runtime={idle}
      />,
    );
    expect(screen.queryByText(/alfred-question/)).not.toBeInTheDocument();
    const card = screen.getByRole("region", { name: "Quel format ?" });
    fireEvent.click(within(card).getByRole("button", { name: "Word" }));
    expect(useAgents.getState().send).toHaveBeenCalledWith(
      "c1",
      { text: "Word", attachments: [], contexts: [] },
      { now: true },
    );
    // Le cœur l’apprend : un choix de l’utilisateur accepte une maquette (`mockup_gate.rs`).
    expect(native.invoke).toHaveBeenCalledWith("agents.mockupGate.said", { conversation: "c1", text: "Word" });
  });

  it("présente l’autorisation dans la même carte, avec ce qui est demandé", () => {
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
    expect(within(card).getByRole("img", { name: "Autorisation demandée" })).toBeInTheDocument();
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
    // Une vignette ; sans panneau à droite ici, le fichier s’ouvre dans une modale, avec ses actions.
    const files = screen.getByRole("list", { name: "Fichiers du tour" });
    fireEvent.click(within(files).getByRole("button", { name: "rapport.pdf" }));
    const dialog = await screen.findByRole("dialog", { name: "rapport.pdf" });
    fireEvent.click(within(dialog).getByRole("button", { name: "Ouvrir" }));
    await waitFor(() =>
      expect(native.invoke).toHaveBeenCalledWith("files.open", { path: "rapport.pdf", base: "/espace" }),
    );
    expect(within(dialog).getByRole("button", { name: "Enregistrer…" })).toBeInTheDocument();
  });

  it("un fichier remis et cité pendant le même tour n’a qu’une vignette, dans la réponse", () => {
    const done = turn("t1", {
      items: [
        {
          kind: "activity",
          id: "a",
          activityKind: "tool",
          title: "Écrire",
          files: ["/espace/bilan.xlsx", "rapport.pdf"],
          status: "completed",
        },
        { kind: "message", id: "m", content: "Fait : `rapport.pdf`." },
      ],
    });
    render(<Transcript conversation={conversation([done])} runtime={idle} />);
    const list = screen.getByRole("list", { name: "Fichiers du tour" });
    expect(
      within(list)
        .getAllByRole("button")
        .map((button) => button.textContent),
    ).toEqual(["rapport.pdf", "bilan.xlsx"]);
    // Le suivi : les mêmes, le plus récent d’abord ; un tour en cours n’a encore rien rendu.
    const at = done.endedAt ?? 0;
    expect(latestFiles(conversation([done]), at)).toEqual(["rapport.pdf", "/espace/bilan.xlsx"]);
  });

  it("le suivi ne garde que les fichiers de la dernière demande, 24 h au plus (AP-115)", () => {
    const giving = (id: string, file: string, endedAt?: number) =>
      turn(id, {
        items: [{ kind: "message", id: `m-${id}`, content: `Fait : \`${file}\`.` }],
        startedAt: 1_000,
        endedAt,
        status: endedAt === undefined ? "running" : "done",
      });
    const old = giving("t1", "ancienne.png", 2_000);
    // La demande suivante les retire dès son départ, avant sa réponse.
    expect(latestFiles(conversation([old]), 3_000)).toEqual(["ancienne.png"]);
    expect(latestFiles(conversation([old, giving("t2", "neuve.png")]), 3_000)).toEqual([]);
    // Un compte rendu ou un worker prolonge la demande : ses fichiers s’ajoutent.
    const asked = conversation([old, giving("t2", "a.pdf", 4_000), giving("task:1", "b.pdf", 5_000)]);
    expect(latestFiles(asked, 6_000)).toEqual(["b.pdf", "a.pdf"]);
    expect(latestFilesUntil(asked, 6_000)).toBe(4_000 + FILES_KEPT_MS);
    // Chacun part 24 h après sa réponse.
    expect(latestFiles(asked, 4_000 + FILES_KEPT_MS)).toEqual(["b.pdf"]);
    expect(latestFiles(asked, 5_000 + FILES_KEPT_MS)).toEqual([]);
    expect(latestFilesUntil(asked, 5_000 + FILES_KEPT_MS)).toBeUndefined();
    expect(latestFiles(undefined, 0)).toEqual([]);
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
    fireEvent.click(screen.getByRole("button", { name: "ventes.xlsx" }));
    const files = await screen.findByRole("dialog", { name: "ventes.xlsx" });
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

  it("ne montre aucune différence Git sous les réponses : ni fichiers modifiés, ni lignes, ni refus d’annuler", () => {
    render(
      <Transcript
        conversation={conversation([
          turn("t1", {
            snapshot: { before: "debut1", after: "fin1" },
            changedFiles: ["src/a.ts"],
            changedLines: { "src/a.ts": { added: 3, removed: 1 } },
          }),
          turn("t2", { startedAt: 3_609_000, endedAt: 3_620_000, undoUnavailable: "Pas de dépôt git." }),
        ])}
        runtime={idle}
      />,
    );
    expect(screen.getByText("Réponse t1")).toBeInTheDocument();
    expect(screen.queryByText(/src\/a\.ts/)).toBeNull();
    expect(screen.queryByText(/[+−]\d/)).toBeNull();
    expect(screen.queryByText(/Pas de dépôt git/)).toBeNull();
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
    // Une ligne s’ouvre sur place ; le fichier s’ouvre par le lien de son détail (D-743). La commande arrêtée le dit.
    // Une édition ne montre pas ses lignes.
    fireEvent.click(screen.getByRole("button", { name: /Modifié page\.tsx/ }));
    fireEvent.click(screen.getByRole("button", { name: "page.tsx" }));
    expect(open).toHaveBeenCalledWith("src/page.tsx");
    fireEvent.click(screen.getByRole("button", { name: /Lu notes\/plan\.md/ }));
    fireEvent.click(screen.getByRole("button", { name: "notes/plan.md" }));
    expect(open).toHaveBeenCalledWith("notes/plan.md");
    expect(screen.getByText("Arrêté")).toBeInTheDocument();
  });
});

describe("outils groupés", () => {
  it("les appels qui se suivent tiennent sur une ligne : l’action en cours pendant, une icône et un nombre après", () => {
    const tool = (id: string, status: string) =>
      ({ kind: "activity", id, activityKind: "command", title: `Exécuté commande ${id}`, status }) as never;
    const { rerender } = render(
      <Activities startedAt={0} activities={[tool("a", "completed"), tool("b", "running")]} />,
    );
    const line = screen.getByRole("button", { name: "2 outils · 1 en cours" });
    // Repliée : les neuf carrés et l’action en cours, dite au présent (D-740, D-741).
    expect(line).toHaveAttribute("aria-expanded", "false");
    expect(line.querySelectorAll("[data-work-squares]")).toHaveLength(1);
    expect(line).toHaveTextContent("Lance commande b");
    expect(line).not.toHaveTextContent("commande a");
    rerender(
      <Activities startedAt={0} activities={[tool("a", "completed"), tool("b", "running"), tool("c", "running")]} />,
    );
    expect(screen.getByRole("button", { name: "3 outils · 2 en cours" })).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(screen.getByRole("button", { name: "3 outils · 2 en cours" }));
    const list = screen.getByRole("list");
    expect(within(list).getAllByRole("listitem")).toHaveLength(3);
    // « En cours » est lu, sans autre animation.
    expect(within(list).getAllByText("En cours")).toHaveLength(2);
    expect(document.querySelectorAll("[data-work-squares]")).toHaveLength(1);
    rerender(
      <Activities
        durationMs={42_000}
        activities={[tool("a", "completed"), tool("b", "completed"), tool("c", "completed")]}
      />,
    );
    const done = screen.getByRole("button", { name: "3 outils exécutés · 42 s" });
    expect(done.querySelectorAll('[data-work-kind="command"]')).toHaveLength(1);
    expect(done).toHaveTextContent("342 s");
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
  it("un outil isolé entre deux messages est une ligne, qui dit sa commande tant qu’elle tourne", () => {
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
    expect(line).toHaveTextContent("Lance npm test");
    // Un seul signe de travail dans le fil (D-740).
    const thread = screen.getByRole("region", { name: "Conversation de Factures" });
    expect(thread.querySelectorAll("[data-work-squares]")).toHaveLength(1);
    fireEvent.click(line);
    expect(within(screen.getByRole("list")).getByText("npm test")).toBeInTheDocument();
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
          activity("c", {
            activityKind: "search",
            title: "Recherche web",
            detail: "météo Lyon",
            content: 'Links: [{"title":"Prévisions","url":"https://www.meteo.fr/lyon"}]',
          }),
          activity("e", {
            activityKind: "command",
            title: "Recherche",
            actions: [{ type: "search", query: "total" }],
            content: "src/a.ts:12:const total = 1",
          }),
          activity("d", {
            activityKind: "file",
            title: "Fichiers",
            actions: [{ type: "edit", path: "a.ts", added: 2, removed: 1 }],
          }),
        ]}
      />,
    );
    const summary = screen.getByRole("button", { name: /^5 outils exécutés/ });
    expect(summary).toHaveAttribute("aria-expanded", "false");
    fireEvent.click(summary);
    expect(screen.getAllByTitle(/^Exécuté/)).toHaveLength(2);
    expect(screen.getByText("git status --short")).toBeInTheDocument();
    expect(screen.getByText("ls -la")).toBeInTheDocument();
    // Un clic dessine ce que l’appel a donné, sous sa ligne : pages consultées, lignes trouvées (D-743).
    const search = screen.getByRole("button", { name: /Cherché sur le Web météo Lyon/ });
    fireEvent.click(search);
    expect(search).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByText("Prévisions")).toBeInTheDocument();
    expect(screen.getByText("meteo.fr")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: /Recherché total/ }));
    expect(screen.queryByText("Prévisions")).toBeNull();
    expect(screen.getByText("a.ts:12")).toBeInTheDocument();
    // Une modification dit son fichier, sans compter ses lignes ; sans `onOpenFile`, il reste du texte.
    expect(screen.getByText("a.ts")).toBeInTheDocument();
    expect(screen.queryByRole("button", { name: "a.ts" })).toBeNull();
  });

  it("ne dit rien du travail d’un tour sans outil, et mesure le temps écoulé à la seconde", () => {
    render(<Transcript conversation={conversation([turn("t1")])} runtime={idle} />);
    expect(document.querySelector("[data-work-summary], [data-activity-group]")).toBeNull();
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
    expect(screen.getByText("Réflexion en cours")).toBeInTheDocument();
    expect(screen.getByRole("timer")).toHaveTextContent("1 h 2 min 3 s");
    // Dès le premier outil, sa ligne porte le travail et le compte des appels.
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
    expect(screen.getByRole("button", { name: /^2 outils · 1 en cours/ })).toBeInTheDocument();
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
    expect(useAgents.getState().send).toHaveBeenCalledWith(
      "c1",
      { text: "Markdown", attachments: [], contexts: [] },
      { now: true },
    );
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
