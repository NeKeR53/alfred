import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createElement } from "react";
import { describe, expect, it, vi } from "vitest";
import { notify } from "../../../shell/notifications";
import { openAnnounced } from "../../pill/announced";
import { slots } from "../slots";
import { AgentMarkdown } from "../transcript/AgentMarkdown";
import { contentFromLink, openContent } from "./contentLinks";

vi.mock("../../pill/announced", () => ({ openAnnounced: vi.fn() }));
vi.mock("../../../shell/notifications", () => ({ notify: vi.fn() }));

// La prise que `app/register.ts` remplit dans l’application.
slots.openContent = openAnnounced;

describe("liens vers un contenu montré (AP-167)", () => {
  it("lit l’identifiant et laisse les autres liens", () => {
    expect(contentFromLink("#contenu:content:abc")).toBe("content:abc");
    expect(contentFromLink("#vue:abc")).toBeNull();
    expect(contentFromLink("https://exemple.fr")).toBeNull();
  });

  it("ouvre en grand, et dit quand le contenu n’est plus gardé", async () => {
    vi.mocked(openAnnounced).mockResolvedValueOnce({ preview: { question: "content:abc", item: "1" } } as never);
    await openContent("content:abc");
    expect(openAnnounced).toHaveBeenCalledWith("content:abc");
    expect(notify).not.toHaveBeenCalled();
    vi.mocked(openAnnounced).mockResolvedValueOnce({ preview: null } as never);
    await openContent("content:parti");
    expect(notify).toHaveBeenCalledWith({ title: "Ce contenu n’est plus gardé.", tone: "info" });
  });

  it("le lien du fil passe le filtre d’adresses du Markdown et rouvre le contenu", async () => {
    vi.mocked(openAnnounced).mockResolvedValue({ preview: { question: "content:fil", item: "1" } } as never);
    render(createElement(AgentMarkdown, { text: "À voir : [Devis \\[v2\\]](#contenu:content:fil)", cwd: "/" }));
    await userEvent.setup().click(screen.getByRole("link", { name: "Devis [v2]" }));
    expect(openAnnounced).toHaveBeenCalledWith("content:fil");
  });
});
