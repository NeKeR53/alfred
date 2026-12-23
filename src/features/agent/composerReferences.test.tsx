import { act, fireEvent, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { Snapshot } from "../../lib/types";
import { useShell } from "../../shell/store";
import { Composer } from "./Composer";
import { resetComposerDrafts } from "./drafts";
import {
  type ComposerReference,
  type ComposerReferenceMention,
  clearReferenceCatalogs,
  loadComposerReferences,
  referenceInstructions,
  trimComposerReferences,
} from "./lib/composerReferences";
import { type Conversation, outgoingText, type UserMessage } from "./model";
import { render } from "./socle.test-helper";
import { useAgents } from "./store";

const native = vi.hoisted(() => {
  window.matchMedia ??= ((query: string) => ({
    matches: false,
    media: query,
    addEventListener: () => undefined,
    removeEventListener: () => undefined,
  })) as unknown as typeof window.matchMedia;
  return { invoke: vi.fn(), listeners: new Map<string, () => void>() };
});
vi.mock("../../lib/native", async (importOriginal) => ({
  ...(await importOriginal<typeof import("../../lib/native")>()),
  invoke: native.invoke,
  onNativeEvent: vi.fn((name: string, handler: () => void) => {
    native.listeners.set(name, handler);
    return () => undefined;
  }),
}));

const commands: ComposerReference[] = [
  { kind: "command", name: "publier", path: "/projet/.claude/commands/publier.md", description: "Publie le module" },
];
const skills: ComposerReference[] = [
  { kind: "skill", name: "relire-page", path: "/projet/.claude/skills/relire-page/SKILL.md" },
];
const files: ComposerReference[] = [
  { kind: "file", name: "modules/notes/pages/liste.tsx", path: "/projet/modules/notes/pages/liste.tsx" },
  { kind: "file", name: "modules/notes/", path: "/projet/modules/notes" },
];

const conversation: Conversation = {
  id: "c1",
  title: "Nouvelle conversation",
  provider: "claude",
  cwd: "/projet",
  autonomy: "ask",
  createdAt: 0,
  updatedAt: 0,
  archived: false,
  unread: false,
  started: false,
  turns: [],
};

let sent: UserMessage[];

beforeEach(() => {
  sent = [];
  clearReferenceCatalogs();
  resetComposerDrafts();
  native.invoke.mockReset();
  native.invoke.mockImplementation(async (command: string, args: Record<string, unknown> = {}) => {
    if (command === "composer.references") {
      if (args.kind === "file") return files.filter((item) => item.name.includes(String(args.query)));
      return args.kind === "skill" ? skills : commands;
    }
    return null;
  });
  useShell.setState({
    snapshot: { path: "/projet", name: "Espace", accent: null, sections: [], settingsPages: [] } as unknown as Snapshot,
  });
  useAgents.setState({
    ready: true,
    send: async (_id: string, message: UserMessage) => {
      sent.push(message);
    },
  });
});

async function editor() {
  const input = screen.getByRole("textbox", { name: /^Message à / });
  await waitFor(() => expect(input).toHaveAttribute("contenteditable", "true"));
  return input;
}

describe("références de la saisie", () => {
  it("« / » propose commandes et skills, « @ » les fichiers ; chaque choix devient une pastille qui part avec le message", async () => {
    const user = userEvent.setup();
    render(<Composer conversation={conversation} responding={false} />);
    const input = await editor();

    await user.click(input);
    await user.keyboard("/rel");
    const listed = await screen.findByRole("listbox", { name: "Suggestions : Skill ou commande" });
    await within(listed).findByRole("option", { name: /relire-page/ });
    expect(native.invoke).toHaveBeenCalledWith("composer.references", {
      cwd: "/projet",
      provider: "claude",
      kind: "command",
      query: "",
    });
    expect(native.invoke).toHaveBeenCalledWith("composer.references", {
      cwd: "/projet",
      provider: "claude",
      kind: "skill",
      query: "",
    });
    await user.keyboard("{Enter}");
    // La mention tapée laisse place à une pastille non éditable, avec son « × ».
    const pill = await within(input).findByText("/relire-page");
    expect(pill.closest('[contenteditable="false"]')).not.toBeNull();
    expect(within(input).getByRole("button", { name: "Retirer /relire-page" })).toBeInTheDocument();
    expect(screen.queryByRole("listbox")).toBeNull();

    await user.keyboard(" puis vérifie @liste");
    const found = await screen.findByRole("listbox", { name: "Suggestions : Fichier du dossier" });
    fireEvent.mouseDown(await within(found).findByRole("option", { name: /liste\.tsx/ }));
    await within(input).findByText("@liste.tsx");

    // Une pastille retirée par son « × » ne part pas.
    await user.keyboard(" /pub");
    await within(await screen.findByRole("listbox")).findByRole("option", { name: /publier/ });
    await user.keyboard("{Tab}");
    await within(input).findByText("/publier");
    await user.click(within(input).getByRole("button", { name: "Retirer /publier" }));
    await waitFor(() => expect(within(input).queryByText("/publier")).toBeNull());

    await user.click(screen.getByRole("button", { name: "Envoyer" }));
    await waitFor(() => expect(sent).toHaveLength(1));
    expect(sent[0].text).toBe("puis vérifie");
    const references = sent[0].references as ComposerReferenceMention[];
    expect(references.map((item) => [item.name, item.offset])).toEqual([
      ["relire-page", 0],
      ["modules/notes/pages/liste.tsx", 12],
    ]);
    const outgoing = outgoingText(sent[0]);
    expect(outgoing).toContain("Utilise le skill $relire-page.");
    expect(outgoing).toContain('Fichier ou dossier référencé : @"/projet/modules/notes/pages/liste.tsx"');
    expect(outgoing).not.toContain("publier");
  });

  it("« $ » ne propose que les skills", async () => {
    const user = userEvent.setup();
    render(<Composer conversation={conversation} responding={false} />);
    const input = await editor();
    await user.click(input);
    await user.keyboard("$re");
    const listed = await screen.findByRole("listbox", { name: "Suggestions : Skill" });
    await within(listed).findByRole("option", { name: /relire-page/ });
    expect(within(listed).queryByRole("option", { name: /publier/ })).toBeNull();
  });

  it("Échap ferme la liste sans rien insérer", async () => {
    const user = userEvent.setup();
    render(<Composer conversation={conversation} responding={false} />);
    const input = await editor();
    await user.click(input);
    await user.keyboard("@notes");
    await screen.findByRole("listbox", { name: "Suggestions : Fichier du dossier" });
    await user.keyboard("{Escape}");
    expect(screen.queryByRole("listbox")).toBeNull();
    expect(input).toHaveTextContent("@notes");
  });

  it("le menu « + » insère le déclencheur au curseur, précédé d’une espace, et ouvre les suggestions", async () => {
    const user = userEvent.setup();
    render(<Composer conversation={conversation} responding={false} />);
    const input = await editor();
    await user.click(input);
    await user.keyboard("Regarde");
    await user.click(screen.getByRole("button", { name: "Ajouter au message" }));
    expect(screen.getByRole("menuitem", { name: "Joindre des fichiers…" })).toBeInTheDocument();
    expect(screen.getByRole("menuitem", { name: /^Skill ou commande/ })).toBeInTheDocument();
    await user.click(screen.getByRole("menuitem", { name: /^Fichier du dossier/ }));
    await waitFor(() => expect(input).toHaveTextContent("Regarde @"));
    await screen.findByRole("listbox", { name: "Suggestions : Fichier du dossier" });
  });
});

describe("positions et consignes des références", () => {
  it("les pastilles suivent le texte rogné à l’envoi", () => {
    const mention = (offset: number): ComposerReferenceMention => ({
      id: String(offset),
      offset,
      kind: "file",
      name: "a",
      path: "/a",
    });
    expect(
      trimComposerReferences("  bonjour  ", [mention(0), mention(9), mention(11)]).map((item) => item.offset),
    ).toEqual([0, 7, 7]);
  });

  it("consignes de OneApp : l’agent reçoit le chemin, l’interface n’affiche que le nom", () => {
    expect(
      referenceInstructions([
        { kind: "file", name: "src/a.ts", path: "/p/src/a.ts" },
        { kind: "skill", name: "relire", path: "/p/SKILL.md" },
        { kind: "command", name: "publier", path: "/p/publier.md" },
      ]),
    ).toBe(
      [
        'Fichier ou dossier référencé : @"/p/src/a.ts"',
        "Utilise le skill $relire.",
        'Applique la commande /publier définie dans "/p/publier.md".',
      ].join("\n"),
    );
  });

  it("Codex : les skills viennent de Rust (`skills/list`), et le catalogue est gardé 30 s", async () => {
    const previous = native.invoke.getMockImplementation();
    native.invoke.mockImplementation(async (command: string, args: unknown) =>
      command === "agents.skills"
        ? [{ kind: "skill", name: "relire", path: "/s/relire/SKILL.md", description: "Relit" }]
        : previous?.(command, args),
    );
    const found = await loadComposerReferences("/projet", "codex", "skill", "");
    expect(found).toEqual([{ kind: "skill", name: "relire", path: "/s/relire/SKILL.md", description: "Relit" }]);
    expect(native.invoke).toHaveBeenCalledWith("agents.skills", { cwd: "/projet" });
    // `/` réunit les commandes lues par Alfred et les skills de Codex, sans relancer le CLI.
    await act(async () => {
      const all = await loadComposerReferences("/projet", "codex", "command", "");
      expect(all.map((item) => item.name)).toEqual(["publier", "relire"]);
    });
    expect(native.invoke.mock.calls.filter(([command]) => command === "agents.skills")).toHaveLength(1);
    expect(native.invoke).not.toHaveBeenCalledWith("composer.references", expect.objectContaining({ kind: "skill" }));
  });
});

describe("références d’une conversation de page", () => {
  it("« $ » et « / » ne proposent que les skills du module de la page, quel que soit le harnais", async () => {
    native.invoke.mockImplementation(async (command: string, args: Record<string, unknown> = {}) =>
      command === "composer.references" && args.conversation === "page-1"
        ? [{ kind: "skill", name: "pptx", path: "/e/skills/pptx/SKILL.md", description: "Présentations" }]
        : [{ kind: "skill", name: "autre", path: "/s/autre/SKILL.md" }],
    );
    for (const provider of ["claude", "codex", "opencode"] as const) {
      clearReferenceCatalogs();
      for (const kind of ["skill", "command"] as const) {
        const found = await loadComposerReferences("/projet", provider, kind, "", { conversation: "page-1" });
        expect(found.map((item) => item.name)).toEqual(["pptx"]);
      }
    }
    expect(native.invoke).not.toHaveBeenCalledWith("agents.skills", expect.anything());
    expect(native.invoke).not.toHaveBeenCalledWith("composer.references", expect.objectContaining({ kind: "command" }));
  });

  it("une conversation d’Alfred sur un module ne propose que ses skills ; sans module, tout reste", async () => {
    native.invoke.mockImplementation(async (command: string, args: Record<string, unknown> = {}) =>
      command === "composer.references" && args.module === "pptx"
        ? [{ kind: "skill", name: "pptx", path: "/e/skills/pptx/SKILL.md" }]
        : [{ kind: "skill", name: "autre", path: "/s/autre/SKILL.md" }],
    );
    const bound = { ...conversation, id: "alfred-1", module: "pptx" };
    const user = userEvent.setup();
    const { unmount } = render(<Composer conversation={bound} responding={false} />);
    await user.click(await editor());
    await user.keyboard("$");
    const listed = await screen.findByRole("listbox");
    expect(await within(listed).findByRole("option", { name: /pptx/ })).toBeInTheDocument();
    expect(within(listed).queryByRole("option", { name: /autre/ })).not.toBeInTheDocument();
    expect(native.invoke).toHaveBeenCalledWith("composer.references", {
      cwd: "/projet",
      provider: "claude",
      kind: "skill",
      query: "",
      conversation: "alfred-1",
      module: "pptx",
    });
    unmount();
    clearReferenceCatalogs();
    const free = await loadComposerReferences("/projet", "claude", "skill", "");
    expect(free.map((item) => item.name)).toEqual(["autre"]);
  });
});

describe("références d’une conversation d’agent", () => {
  const held = { ...conversation, id: "veille-1", agent: "veille" };
  const skill = (name: string) => ({ kind: "skill", name, path: `/e/skills/${name}/SKILL.md` });
  /** Skills de la fiche, dits par le cœur ; tout le reste vient du harnais. */
  let card: string[];

  beforeEach(() => {
    card = ["un", "deux", "trois"];
    native.invoke.mockImplementation(async (command: string, args: Record<string, unknown> = {}) => {
      if (command === "composer.references" && args.agent === "veille") return card.map(skill);
      return command === "composer.references" || command === "agents.skills" ? [...skills, ...commands] : null;
    });
  });

  const offered = async () => {
    const listed = await screen.findByRole("listbox");
    const options = await within(listed).findAllByRole("option");
    return options.map((option) => option.textContent?.match(/un|deux|trois|quatre|relire-page|publier/)?.[0]).sort();
  };

  it("« / » et « $ » ne proposent que les skills de la fiche, avec les trois harnais", async () => {
    for (const provider of ["claude", "codex", "opencode"] as const) {
      for (const trigger of ["/", "$"]) {
        clearReferenceCatalogs();
        resetComposerDrafts();
        const user = userEvent.setup();
        const { unmount } = render(<Composer conversation={{ ...held, provider }} responding={false} />);
        await user.click(await editor());
        await user.keyboard(trigger);
        expect(await offered()).toEqual(["deux", "trois", "un"]);
        unmount();
      }
    }
    expect(native.invoke).not.toHaveBeenCalledWith("agents.skills", expect.anything());
    expect(native.invoke).not.toHaveBeenCalledWith("composer.references", expect.objectContaining({ kind: "command" }));
  });

  it("une fiche modifiée vaut dès l’ouverture suivante ; un autre agent n’a pas la liste du premier", async () => {
    const scope = { conversation: "veille-1", agent: "veille" };
    const names = async (agent: string) =>
      (await loadComposerReferences("/projet", "opencode", "command", "", { ...scope, agent })).map(({ name }) => name);
    expect(await names("veille")).toEqual(["deux", "trois", "un"]);
    card = ["quatre"];
    expect(await names("veille")).toEqual(["deux", "trois", "un"]);
    native.listeners.get("roster:changed")?.();
    expect(await names("veille")).toEqual(["quatre"]);
    expect(await names("autre")).toEqual(["publier", "relire-page"]);
  });

  it("d’Alfred à un agent, le menu ne montre jamais la liste d’avant, même avec une lecture lente", async () => {
    const user = userEvent.setup();
    const { rerender } = render(<Composer conversation={{ ...held, agent: undefined }} responding={false} />);
    await user.click(await editor());
    await user.keyboard("/");
    expect(await offered()).toContain("publier");
    await user.keyboard("{Backspace}");
    native.invoke.mockClear();
    let answer = (_skills: ReturnType<typeof skill>[]) => {};
    native.invoke.mockImplementation((command: string) =>
      command === "composer.references"
        ? new Promise((resolve) => {
            answer = resolve;
          })
        : Promise.resolve(null),
    );
    rerender(<Composer conversation={held} responding={false} />);
    await user.click(await editor());
    await user.keyboard("/");
    expect(screen.queryByRole("option")).toBeNull();
    await waitFor(() => expect(native.invoke).toHaveBeenCalledWith("composer.references", expect.anything()));
    expect(screen.queryByRole("option")).toBeNull();
    await act(async () => answer([skill("un")]));
    expect(await offered()).toEqual(["un"]);
  });

  it("Alfred et Builder gardent les commandes et les skills du harnais", async () => {
    for (const agent of [undefined, "alfred", "builder"]) {
      clearReferenceCatalogs();
      resetComposerDrafts();
      const user = userEvent.setup();
      const { unmount } = render(<Composer conversation={{ ...held, agent }} responding={false} />);
      await user.click(await editor());
      await user.keyboard("/");
      expect(await offered()).toContain("publier");
      unmount();
    }
  });

  it("sans skill coché, le menu est vide ; une lecture qui échoue se dit ; une lecture sans réponse ne bloque pas la saisie", async () => {
    const user = userEvent.setup();
    card = [];
    const first = render(<Composer conversation={held} responding={false} />);
    await user.click(await editor());
    await user.keyboard("/");
    await waitFor(() => expect(native.invoke).toHaveBeenCalled());
    expect(screen.queryByRole("option")).toBeNull();
    first.unmount();

    clearReferenceCatalogs();
    resetComposerDrafts();
    native.invoke.mockRejectedValue(new Error("La fiche est illisible."));
    await expect(
      loadComposerReferences("/projet", "opencode", "skill", "", { conversation: "veille-1", agent: "veille" }),
    ).rejects.toThrow("La fiche est illisible.");

    native.invoke.mockImplementation((command: string) =>
      command === "composer.references" ? new Promise(() => undefined) : Promise.resolve(null),
    );
    render(<Composer conversation={held} responding={false} />);
    const input = await editor();
    await user.click(input);
    await user.keyboard("/un et la suite");
    expect(input).toHaveTextContent("/un et la suite");
  });
});
