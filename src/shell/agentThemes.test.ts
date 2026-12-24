import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { beforeEach, describe, expect, it, vi } from "vitest";

const calls: { command: string; args: Record<string, unknown> }[] = [];
const files = new Map<string, string>();
vi.mock("../lib/native", async (original) => ({
  ...(await original<typeof import("../lib/native")>()),
  invoke: vi.fn(async (command: string, args: Record<string, unknown> = {}) => {
    calls.push({ command, args });
    if (command === "themes.list") {
      return {
        folder: "/données/themes",
        themes: [...files].map(([name, content]) => ({ file: `${name}.json`, content: JSON.parse(content) })),
      };
    }
    if (command === "themes.save") files.set(String(args.name), String(args.content));
    return null;
  }),
}));

window.matchMedia ??= ((query: string) => ({ matches: false, media: query })) as unknown as typeof window.matchMedia;

const { answerThemeRequest, checkTheme } = await import("./agentThemes");
const { useAppearanceStore } = await import("./appearance");
const { SOCLE_THEMES, serializeTheme, themeEditorIssues } = await import("socle-ui");

/** L’exemple de la marche de l’agent (`alfred guide theme`), lu dans le fichier : il doit passer tel quel. */
const MARCHE = readFileSync(resolve(process.cwd(), "docs/espace/marches/theme.md"), "utf8");
const EXAMPLE = JSON.parse(MARCHE.split("```json\n")[1].split("\n```")[0]) as {
  use: boolean;
  theme: { name: string; light: Record<string, string>; dark: Record<string, string> };
};
const BLEU_NUIT = EXAMPLE.theme;
/** Couleurs des cas refusés : un texte presque blanc, un gris trop pâle. */
const PALE = ["#", "e".repeat(6)].join("");
const GREY = ["#", "c0c8d4"].join("");

beforeEach(() => {
  calls.length = 0;
  files.clear();
  localStorage.clear();
  useAppearanceStore.setState({ userThemes: undefined, themeName: "neutre", theme: undefined, textScale: 1 });
});

describe("vérification d’un thème de l’agent", () => {
  it("accepte l’exemple du guide ; un thème prêt renommé n’a que les refus de l’éditeur", () => {
    expect(EXAMPLE.use).toBe(true);
    expect(checkTheme(BLEU_NUIT).issues).toEqual([]);
    expect(checkTheme(JSON.stringify(BLEU_NUIT)).issues).toEqual([]);
    for (const ready of SOCLE_THEMES.filter((theme) => theme.light && theme.dark)) {
      const copy = { ...JSON.parse(serializeTheme(ready)), name: `copie-${ready.name}` };
      // L’éditeur refuse déjà certains accents prêts (accent clair) : les règles en plus ne refusent aucun thème prêt.
      const editor = themeEditorIssues(copy).map((issue) => `Contraste : ${issue}`);
      expect(checkTheme(copy).issues, ready.name).toEqual(editor);
    }
  });

  it("dit précisément ce qui empêche de l’enregistrer", () => {
    const { dark: _dark, ...lightOnly } = BLEU_NUIT;
    const unreadable = {
      ...lightOnly,
      name: "Bleu Nuit",
      label: "",
      light: { ...BLEU_NUIT.light, "fg-3": GREY, accent: "url(evil)" },
    };
    const issues = checkTheme(unreadable).issues.join("\n");
    expect(issues).toContain("name « Bleu Nuit »");
    expect(issues).toContain("label manquant");
    expect(issues).toContain("dark (mode sombre) : il manque surface");
    expect(issues).toMatch(/light : fg-3 \(\S+\) sur surface \(\S+\) donne 1\.\d\d:1, il faut 4\.5:1\. Fonce fg-3/);
    expect(issues).toContain("« light.accent »");
    expect(checkTheme({ ...BLEU_NUIT, name: "ardoise" }).issues.join()).toContain("thème prêt");
    // Les arrondis sont ceux du socle : aucun thème ne les change (socle-ui D-654).
    expect(checkTheme({ ...BLEU_NUIT, radius: { md: "10px" } }).issues.join()).toContain("« radius »");
    expect(checkTheme("{pas du json").issues[0]).toContain("JSON illisible");
  });
});

describe("demandes de l’agent", () => {
  it("refuse un thème illisible sans rien écrire", async () => {
    const theme = { ...BLEU_NUIT, light: { ...BLEU_NUIT.light, fg: PALE } };
    await expect(answerThemeRequest({ action: "save", theme })).rejects.toThrow(
      /rien n’est enregistré[\s\S]*light : fg \(/,
    );
    expect(calls.some((call) => call.command === "themes.save")).toBe(false);
    expect(await answerThemeRequest({ action: "check", theme })).toMatchObject({ ok: false });
  });

  it("enregistre « Bleu nuit », l’active à l’écran et dit comment revenir en arrière", async () => {
    expect(await answerThemeRequest({ action: "check", theme: BLEU_NUIT })).toMatchObject({ ok: true });
    const result = await answerThemeRequest({ action: "save", theme: BLEU_NUIT, use: true });
    expect(result).toMatchObject({
      saved: "bleu-nuit",
      active: "bleu-nuit",
      previous: "neutre",
      undo: "alfred theme use neutre",
    });
    expect(JSON.parse(files.get("bleu-nuit") ?? "{}").label).toBe("Bleu nuit");
    expect(calls).toContainEqual({
      command: "settings.set",
      args: { key: "appearance.socleTheme", value: "bleu-nuit" },
    });
    // L’écran le prend tout de suite : c’est le thème posé sur SocleProvider, et il est gardé pour le prochain lancement.
    expect(useAppearanceStore.getState().theme?.name).toBe("bleu-nuit");
    expect(JSON.parse(localStorage.getItem("alfred.appearance") ?? "{}").themeName).toBe("bleu-nuit");

    // Un second enregistrement du même nom ne remplace qu’à la demande.
    await expect(answerThemeRequest({ action: "save", theme: BLEU_NUIT })).rejects.toThrow(/existe déjà/);
    await answerThemeRequest({ action: "save", theme: { ...BLEU_NUIT, label: "Bleu nuit 2" }, replace: true });
    expect(JSON.parse(files.get("bleu-nuit") ?? "{}").label).toBe("Bleu nuit 2");

    const listed = (await answerThemeRequest({ action: "list" })) as {
      active: string;
      ready: { name: string }[];
      user: { name: string }[];
    };
    expect(listed.active).toBe("bleu-nuit");
    expect(listed.ready.map((theme) => theme.name)).toContain("ardoise");
    expect(listed.user.map((theme) => theme.name)).toEqual(["bleu-nuit"]);
    expect(await answerThemeRequest({ action: "read", name: "bleu-nuit" })).toMatchObject({
      ready: false,
      theme: { name: "bleu-nuit", signature: { navIndicator: "bar" } },
    });
  });

  it("active un thème prêt, avec la taille du texte, et refuse un thème inconnu sans rien changer", async () => {
    const result = await answerThemeRequest({ action: "use", name: "ardoise", textScale: 1.1 });
    expect(result).toMatchObject({ active: "ardoise", previous: "neutre", textScale: 1.1 });
    expect(useAppearanceStore.getState().theme?.name).toBe("ardoise");
    await expect(answerThemeRequest({ action: "use", name: "inconnu" })).rejects.toThrow(/introuvable/);
    await expect(answerThemeRequest({ action: "use", name: "sable", accent: "fuchsia" })).rejects.toThrow(/accent/);
    expect(useAppearanceStore.getState().themeName).toBe("ardoise");
  });
});
