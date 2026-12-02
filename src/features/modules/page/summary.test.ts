import { describe, expect, it } from "vitest";
import type { ModuleOverview } from "../store";
import { accountsSummary, catalogSummary, installedSummary, phrase } from "./summary";

const clean = (phrases: (string | false)[]) => phrases.filter(Boolean);

function module(changes: Partial<ModuleOverview> = {}): ModuleOverview {
  return {
    module: "m",
    name: "M",
    version: "1.0.0",
    description: "",
    readOnly: false,
    hidden: false,
    origin: { kind: "marketplace", name: "Équipe", pinned: false, edited: false },
    setup: { ready: true, left: 0, total: 1 },
    update: null,
    publications: [],
    share: null,
    status: { label: "Actif", tone: "success" },
    ...changes,
  };
}

const update = (changes: Partial<NonNullable<ModuleOverview["update"]>> = {}) => ({
  available: "2.0.0",
  blocked: null,
  pinned: false,
  sourceMissing: false,
  withdrawn: false,
  locallyModified: false,
  edited: false,
  ...changes,
});

const share = (lastError: string | null) => ({ linked: true, url: "u", lastSync: null, lastError, problems: [] });

describe("phrase", () => {
  it("accorde au singulier et au pluriel, et ne dit rien à zéro", () => {
    expect(phrase(0, "mise à jour", "mises à jour")).toBe(false);
    expect(phrase(1, "mise à jour", "mises à jour")).toBe("1 mise à jour");
    expect(phrase(3, "mise à jour", "mises à jour")).toBe("3 mises à jour");
  });
});

describe("installedSummary", () => {
  it("rend le résumé de la maquette, dans son ordre", () => {
    const modules = [
      module(),
      module({ setup: { ready: false, left: 1, total: 2 } }),
      module({ update: update() }),
      module({ share: share("refusé") }),
    ];
    expect(clean(installedSummary(modules))).toEqual(["1 à configurer", "1 mise à jour", "1 partage en échec"]);
  });

  it("met les pluriels et omet les phrases à zéro", () => {
    const modules = [module({ update: update() }), module({ update: update() }), module({ share: share(null) })];
    expect(clean(installedSummary(modules))).toEqual(["2 mises à jour"]);
    expect(clean(installedSummary([module({ share: share("a") }), module({ share: share("b") })]))).toEqual([
      "2 partages en échec",
    ]);
  });

  it("ne compte ni un module désactivé à configurer, ni une mise à jour figée ou bloquée", () => {
    const modules = [
      module({ hidden: true, setup: { ready: false, left: 1, total: 1 } }),
      module({ update: update({ pinned: true }) }),
      module({ update: update({ blocked: "Alfred 2 requis" }) }),
      module({ update: update({ available: null }) }),
    ];
    expect(clean(installedSummary(modules))).toEqual([]);
  });
});

describe("catalogSummary", () => {
  it("dit les illisibles, puis les mises à jour", () => {
    expect(clean(catalogSummary(["Mise à jour", null, "Illisible", "Installé", "Mise à jour"]))).toEqual([
      "1 illisible",
      "2 mises à jour",
    ]);
    expect(clean(catalogSummary([null, "Installé"]))).toEqual([]);
  });
});

describe("accountsSummary", () => {
  it("dit les comptes en erreur, puis ceux à compléter", () => {
    expect(clean(accountsSummary(["pending", "success", "danger", "pending", undefined]))).toEqual([
      "1 en erreur",
      "2 à compléter",
    ]);
    expect(clean(accountsSummary(["success", "neutral"]))).toEqual([]);
  });
});
