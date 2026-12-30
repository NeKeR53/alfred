/**
 * Maquettes (`alfred mockup`) : une page dessinée dans un cadre invisible, le temps d’une image. Elle n’est dans aucun
 * module : elle montre ses données d’exemple, et la coquille ne lui donne ni base, ni fonction, ni service.
 */
import { AlfredError } from "../lib/native";
import type { ResolvedPage } from "../lib/types";

/** Module réservé des cadres de maquette (`src-tauri/src/studio/mockups.rs` porte le même nom). */
export const MOCKUP_MODULE = "~maquettes";

export interface MockupRequest {
  id: string;
  title: string;
  panel: boolean;
}

export function mockupReference(id: string): string {
  return `${MOCKUP_MODULE}/${id}`;
}

export function mockupPage({ id, title }: MockupRequest): ResolvedPage {
  return {
    reference: mockupReference(id),
    module: MOCKUP_MODULE,
    id,
    title,
    icon: null,
    description: "",
    hidden: false,
    readOnly: false,
    missing: false,
    errors: [],
    uses: {},
    panel: null,
  };
}

/** Réponse aux demandes d’un cadre de maquette : les gestes d’affichage sont sans effet, le reste est refusé. */
export function answerMockup(method: string, context: () => unknown): unknown {
  if (method === "shell.context") return context();
  if (method === "shell.state.get") return {};
  if (method === "shell.search.declare") return { query: "" };
  if (method === "menu.sections" || method === "menu.takeActions") return [];
  if (/^(shell|menu|badge)\./.test(method)) return null;
  throw new AlfredError({
    message: "Une maquette ne lit aucune donnée : écris ses données d’exemple dans une constante.",
  });
}
