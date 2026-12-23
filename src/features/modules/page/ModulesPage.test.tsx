/**
 * La fiche de la page Modules passe de l’onglet à la coquille par `useModulesDetail`. Ce fichier de test n’est pas
 * compilé par React Compiler : rien n’y est mémoïsé, comme sous Windows quand le compilateur ne s’applique pas.
 */
import { act, render, screen } from "@testing-library/react";
import { useLayoutEffect } from "react";
import { afterEach, beforeEach, expect, it } from "vitest";
import { SETTINGS_SECTION } from "../../../shell/navigationLayout";
import { useShell } from "../../../shell/store";
import { useModules } from "../store";
import { useModulesDetail, useModulesFrame } from "./ModulesPage";
import { openModules, useModulesPage } from "./open";

beforeEach(() => useShell.setState({ view: { kind: "modules" } }));
afterEach(() => useModulesDetail.setState({ detail: null, open: false }));

/** Comme l’onglet : publie à chaque rendu une fiche neuve. */
function Tab({ label }: { label: string }) {
  const detail = <p>{label}</p>;
  useLayoutEffect(() => {
    useModulesDetail.setState({ detail });
  }, [detail]);
  return null;
}

let shellRenders = 0;

/** Comme la coquille : montre la fiche et contient l’onglet, qu’elle redessine avec elle. */
function Shell() {
  shellRenders += 1;
  const frame = useModulesFrame();
  return (
    <>
      {frame.detail}
      <Tab label="Fiche du module" />
    </>
  );
}

it("une fiche publiée à chaque rendu ne fait pas boucler la coquille, même sans mémoïsation", () => {
  shellRenders = 0;
  render(<Shell />);
  expect(screen.getByText("Fiche du module")).toBeInTheDocument();
  // Une fiche qui change ne redessine plus la coquille : seule sa présence compte.
  const settled = shellRenders;
  for (const text of ["Autre fiche", "Encore une autre"])
    act(() => useModulesDetail.setState({ detail: <p>{text}</p> }));
  expect(screen.getByText("Encore une autre")).toBeInTheDocument();
  expect(shellRenders).toBe(settled);
});

it("hors de la page, la fiche retirée en partant ne redessine pas la coquille", () => {
  shellRenders = 0;
  useModulesDetail.setState({ detail: <p>Fiche</p>, open: true });
  render(<Shell />);
  act(() => useShell.setState({ view: { kind: "activity" } }));
  const settled = shellRenders;
  act(() => useModulesDetail.setState({ detail: null, open: false }));
  expect(shellRenders).toBe(settled);
});

let views: unknown;
/** Lit les onglets que la page donne à la coquille. */
function Views() {
  views = useModulesFrame().views;
  return null;
}

it("la page Création n’a plus d’onglet : seul le tableau de bord de ses modules", () => {
  render(<Views />);
  expect(views).toBeUndefined();
});

it("les modules, les marketplaces, les skills et les comptes s’ouvrent dans les Réglages, pour tout profil", () => {
  const views = { modules: "modules", catalog: "modules:decouvrir", skills: "skills", accounts: "comptes" };
  for (const profile of ["creator", "user"] as const)
    for (const tab of ["modules", "catalog", "skills", "accounts"] as const) {
      act(() => useShell.setState({ profile, view: { kind: "modules" } }));
      openModules({ tab, ...(tab === "catalog" ? { entry: "modules:equipe" } : {}) });
      const shell = useShell.getState();
      expect(shell.view.kind, `${profile} ${tab}`).toBe("settings");
      expect(shell.activeTab[SETTINGS_SECTION]).toBe(views[tab]);
      expect(useModulesPage.getState().tab).toBe(tab);
    }
  expect(useModulesPage.getState().catalog).toBeNull();
  openModules({ tab: "catalog", entry: "modules:equipe" });
  expect(useModulesPage.getState().catalog).toBe("modules:equipe");
});

it("un module fait ici s’ouvre sur la page Création ; un module installé, sur sa page des Réglages", () => {
  const overview = (module: string, kind: string) => ({ module, name: module, origin: { kind } });
  useModules.setState({ overview: [overview("suivi", "local"), overview("factures", "marketplace")] as never });
  act(() => useShell.setState({ profile: "creator", view: { kind: "settings" } }));
  openModules({ module: "suivi" });
  expect(useShell.getState().view.kind).toBe("modules");
  expect(useModulesPage.getState()).toMatchObject({ tab: "dashboard", opened: "suivi" });
  openModules({ module: "factures" });
  expect(useShell.getState().view.kind).toBe("settings");
  expect(useShell.getState().activeTab[SETTINGS_SECTION]).toBe("module:factures");
  // Visiter les Réglages ne ferme pas le module ouvert sur Création.
  openModules({ tab: "skills" });
  expect(useModulesPage.getState().opened).toBe("suivi");
});
