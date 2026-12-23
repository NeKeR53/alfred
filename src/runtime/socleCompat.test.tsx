/** Un module déjà écrit donne encore `description` à ses blocs et à ses listes : le texte ne se perd pas (AP-105). */
import { render, screen } from "@testing-library/react";
import { SocleProvider } from "socle-ui";
import { afterEach, expect, it, vi } from "vitest";
import { DetailPage, ListPage, PageSection } from "./socleCompat";

afterEach(() => vi.restoreAllMocks());

it("la description d’un bloc passe dans le « ? » du titre ; sans titre, elle nomme le bloc", () => {
  const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
  render(
    <SocleProvider>
      <PageSection title="Builds" description="Ce que montrent les pages Jenkins." />
      <PageSection description="Courbe des builds" />
      <PageSection title="Équipe" hint="Qui a lancé." description="Ancien texte" />
      <DetailPage title="Build 42">
        <DetailPage.Section title="Étapes" description="Dans l’ordre du pipeline." />
      </DetailPage>
    </SocleProvider>,
  );
  expect(screen.getByRole("button", { name: "Ce que montrent les pages Jenkins." })).toBeInTheDocument();
  expect(screen.queryByText("Ce que montrent les pages Jenkins.")).toBeNull();
  expect(screen.getByRole("region", { name: "Courbe des builds" })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Qui a lancé." })).toBeInTheDocument();
  expect(screen.getByRole("button", { name: "Dans l’ordre du pipeline." })).toBeInTheDocument();
  // Dit une fois par gabarit, pas à chaque bloc.
  expect(warn.mock.calls.filter(([text]) => String(text).includes("`PageSection`"))).toHaveLength(1);
});

it("un fait court reste visible à côté du titre ; une phrase va dans le « ? »", () => {
  vi.spyOn(console, "warn").mockImplementation(() => {});
  render(
    <SocleProvider>
      <PageSection title="Lumière" description="Salon" />
      <PageSection title="Code" description="5 branches · 3 pull requests" />
      <PageSection title="Règles" description="Elles s’appliquent dans l’ordre." />
    </SocleProvider>,
  );
  expect(screen.getByText("Salon")).toBeInTheDocument();
  expect(screen.getByText("5 branches · 3 pull requests")).toBeInTheDocument();
  expect(screen.queryByText("Elles s’appliquent dans l’ordre.")).toBeNull();
});

it("la description d’une liste passe à son pied, après le résumé du module", () => {
  vi.spyOn(console, "warn").mockImplementation(() => {});
  render(
    <SocleProvider>
      <ListPage
        title="Tickets"
        description="Les tickets de l’équipe."
        rows={[{ id: "1", name: "Panne" }]}
        columns={[{ id: "name", label: "Nom" }]}
        count={false}
        summary={["1 urgent"]}
        empty={{ title: "Aucun ticket" }}
      />
    </SocleProvider>,
  );
  expect(screen.getByText(/Les tickets de l’équipe\./).parentElement).toHaveTextContent(
    /1 urgent.*Les tickets de l’équipe\./,
  );
});
