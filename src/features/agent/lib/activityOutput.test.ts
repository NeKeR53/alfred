import { expect, it } from "vitest";
import { numberedText, searchFindings, testChecks, webPages } from "./activityOutput";

it("lit les lignes trouvées par une recherche, chemins Windows compris", () => {
  expect(searchFindings("src/a.ts:12:  const total = 1\nC:\\e\\b.ts:3:total()\n")).toEqual([
    { title: "src/a.ts:12", text: "const total = 1" },
    { title: "C:\\e\\b.ts:3", text: "total()" },
  ]);
  expect(searchFindings("Found 2 files\nsrc/a.ts\nsrc/b.ts")).toBeUndefined();
  expect(searchFindings("")).toBeUndefined();
});

it("retire les numéros de ligne d’un fichier lu et garde le premier", () => {
  expect(numberedText("    12→import a\n    13→\n    14→export b\n\n<note>")).toEqual({
    text: "import a\n\nexport b",
    from: 12,
  });
  expect(numberedText("1\tun\n2\tdeux")).toEqual({ text: "un\ndeux", from: 1 });
  expect(numberedText("texte simple")).toEqual({ text: "texte simple" });
  expect(numberedText("3→a\n9→b")).toEqual({ text: "3→a\n9→b" });
});

it("compte les essais de Vitest, Jest, Cargo et Pytest", () => {
  expect(
    testChecks(" Test Files  1 failed | 3 passed (4)\n\u001b[2m      Tests \u001b[22m 2 failed | 64 passed (66)"),
  ).toEqual({
    passed: 64,
    failed: 2,
  });
  expect(testChecks("Tests:       1 failed, 3 passed, 4 total")).toEqual({ passed: 3, failed: 1 });
  expect(
    testChecks("test result: ok. 12 passed; 0 failed; 1 ignored\ntest result: FAILED. 3 passed; 1 failed;"),
  ).toEqual({
    passed: 15,
    failed: 1,
  });
  expect(testChecks("==== 2 failed, 10 passed in 1.20s ====")).toEqual({ passed: 10, failed: 2 });
  expect(testChecks("npm run build : terminé")).toBeUndefined();
});

it("lit les pages d’une recherche web", () => {
  expect(webPages('Web search results\n\nLinks: [{"title":"Cuivre","url":"https://www.lme.com/cu"}]\n\nTexte')).toEqual(
    [{ title: "Cuivre", text: "lme.com" }],
  );
  expect(webPages("Links: [coupé")).toBeUndefined();
});
