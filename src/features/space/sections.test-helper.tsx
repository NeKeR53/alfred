/**
 * Pour les tests des rubriques des Réglages : rend les sections d’un crochet `useXxxSections()` (ou la vue d’un
 * crochet `useXxxRubric()`, avec son état et sa progression) dans `SettingsPage`,
 * sous le `SocleProvider` que `tests/setup.ts` pose autour de chaque rendu.
 */
import { render } from "@testing-library/react";
import type { ReactNode } from "react";
import { SettingsPage, type SettingsSection } from "socle-ui";
import type { RubricView } from "../../shell/types";

/**
 * Par défaut, les sections « avancées » sont rendues dépliées, comme les autres : chaque test vise le comportement
 * d’une section, pas le repli « Avancé » de SettingsPage. `{ fold: true }` garde le repli, pour le vérifier.
 */
export function renderSections(
  useSections: () => SettingsSection[] | RubricView,
  label = "Rubrique",
  { fold = false } = {},
) {
  // biome-ignore lint/correctness/noComponentHookFactories: hôte de test, créé une fois par rendu pour le crochet donné.
  function Host() {
    const described = useSections();
    const {
      sections: all,
      status,
      progress,
    }: RubricView = Array.isArray(described) ? { sections: described } : described;
    const sections = fold ? all : all.map((section) => ({ ...section, advanced: false }));
    return (
      <SettingsPage
        groups={[
          {
            id: "test",
            categories: [
              {
                id: "test",
                label,
                icon: <span />,
                sections,
                ...(status ? { status } : {}),
                ...(progress ? { progress } : {}),
              },
            ],
          },
        ]}
        selectedId="test"
      />
    );
  }
  return renderWithSocle(<Host />);
}

/** `tests/setup.ts` pose déjà `SocleProvider` autour de chaque rendu. */
export function renderWithSocle(node: ReactNode) {
  return render(node);
}

/**
 * Lance l’action d’une ligne de réglage (`item`) : son bouton s’il est visible dans la ligne (bouton à texte de
 * l’action principale, D-679, ou bouton-icône), sinon l’entrée du menu « … » du groupe « Actions sur {ligne} ».
 */
export async function pressRowAction(
  user: { click: (element: Element) => Promise<void> },
  row: string,
  action: string | RegExp,
) {
  const { screen, within } = await import("@testing-library/react");
  const group = screen.queryByRole("group", { name: `Actions sur ${row}` });
  const line =
    group?.closest<HTMLElement>("[data-setting]") ??
    screen.queryAllByText(row)[0]?.closest<HTMLElement>("[data-setting]") ??
    null;
  const direct = line ? within(line).queryByRole("button", { name: action }) : null;
  if (direct) {
    await user.click(direct);
    return;
  }
  const buttons = within(group ?? screen.getByRole("group", { name: `Actions sur ${row}` })).getAllByRole("button");
  await user.click(buttons[buttons.length - 1]);
  await user.click(await screen.findByRole("menuitem", { name: action }));
}

/** Le bouton d’un `Select` de Socle, par son libellé (son nom contient aussi la valeur choisie). */
export async function selectButton(label: string) {
  const { screen } = await import("@testing-library/react");
  const pattern = new RegExp(label.replace(/[.*+?^${}()|[\]\\]/g, "\\$&"));
  return screen.getByRole("button", { name: pattern });
}

/** Choisit une option d’un `Select` de Socle. */
export async function pickOption(
  user: { click: (element: Element) => Promise<void> },
  label: string,
  option: string | RegExp,
) {
  const { screen } = await import("@testing-library/react");
  await user.click(await selectButton(label));
  await user.click(await screen.findByRole("option", { name: option }));
}
