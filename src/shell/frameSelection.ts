/** Élément choisi publié par une page, que ses panneaux reçoivent. */

export const selections = new Map<string, unknown>();
export const selectionListeners = new Set<(page: string) => void>();

export function selectionOf(page: string): unknown {
  return selections.get(page) ?? null;
}

/** Sélection d’un hôte donnée par la coquille (données d’une vue de conversation) : ses panneaux la reçoivent. */
export function publishSelection(page: string, selection: unknown) {
  if (Object.is(selections.get(page), selection)) return;
  selections.set(page, selection ?? null);
  for (const listener of selectionListeners) listener(page);
}

export function onSelectionChange(listener: (page: string) => void): () => void {
  selectionListeners.add(listener);
  return () => {
    selectionListeners.delete(listener);
  };
}
