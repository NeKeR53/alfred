import { fireEvent } from "@testing-library/react";

/**
 * Survole la ligne qui contient `inside` (un élément de la ligne, ou la ligne elle-même) : socle-ui ne monte les
 * actions d’une ligne que survolée, avec le focus ou son menu ouvert (D-571). Rend la ligne, pour `within`.
 */
export function hoverRow(inside: Element): HTMLElement {
  const row = (inside.closest('[role="row"]') ?? inside) as HTMLElement;
  fireEvent.pointerOver(row);
  return row;
}
