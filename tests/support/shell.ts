import { screen, waitFor } from "@testing-library/react";

/** L’arbre de la navigation principale (Sidebar de Socle) : une ligne (`row`) par section ou entrée. */
export async function findNavigation(): Promise<HTMLElement> {
  let tree: HTMLElement | undefined;
  await waitFor(() => {
    tree = screen.getAllByRole("treegrid", { name: "Navigation principale" })[0];
  });
  return tree as HTMLElement;
}

export function getNavigation(): HTMLElement {
  return screen.getAllByRole("treegrid", { name: "Navigation principale" })[0];
}

/**
 * Le menu de gauche (repère `navigation` de la Sidebar), qu’il ait des sections ou non : depuis socle-ui 2.13 (D-623),
 * l’arbre « Navigation principale » n’existe que si l’espace a des sections.
 */
export async function findShellNavigation(): Promise<HTMLElement> {
  return screen.findByRole("navigation", { name: "Navigation principale" });
}
