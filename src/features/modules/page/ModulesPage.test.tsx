/**
 * La fiche de la page Modules passe de l’onglet à la coquille par `useModulesDetail`. Ce fichier de test n’est pas
 * compilé par React Compiler : rien n’y est mémoïsé, comme sous Windows quand le compilateur ne s’applique pas.
 */
import { act, render, screen } from "@testing-library/react";
import { useLayoutEffect } from "react";
import { afterEach, beforeEach, expect, it } from "vitest";
import { useShell } from "../../../shell/store";
import { useModulesDetail, useModulesFrame } from "./ModulesPage";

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
