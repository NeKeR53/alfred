/**
 * « Créer » une icône (AP-164) : le harnais d’Alfred reçoit la description et rend un SVG, par l’appel unique sans
 * outil déjà utilisé par les pages (`oneShot`, les trois harnais). Le cœur dit si la réponse donne un dessin
 * (`roster.previewLook`) ; sinon une seule nouvelle demande, puis l’erreur se dit. Rien n’est enregistré.
 */
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import { loadOneShot } from "../agent/api";
import type { AgentDrawing } from "./agentDrawing";

export interface LookPreview {
  /** L’image nettoyée, en adresse `data:`. */
  data: string;
  glyph: AgentDrawing | null;
}

export const previewLook = (args: { data: string } | { svg: string }) =>
  invoke<LookPreview>("roster.previewLook", args);

const INSTRUCTION =
  "Dessine une icône pour un agent, à partir de la description donnée en contexte. Rends un seul SVG : viewBox « 0 0 24 24 », fill « none », stroke « currentColor », stroke-width « 2 », stroke-linecap et stroke-linejoin « round ». Seulement des éléments path, circle, ellipse, rect, line, polyline ou polygon (et des groupes sans transform). Ni texte, ni couleur, ni style, ni dégradé, ni transform. Un dessin simple, lisible à 16 px, dans la marge de 2 à 22.";

export async function drawIcon(
  description: string,
  signal: AbortSignal,
  notADrawing: string,
): Promise<LookPreview & { glyph: AgentDrawing }> {
  const { oneShot } = await loadOneShot();
  let reason = notADrawing;
  for (let attempt = 0; attempt < 2; attempt++) {
    const answer = (await oneShot(
      {
        instruction: attempt ? `${INSTRUCTION}\nTa réponse précédente n’a pas convenu : ${reason}` : INSTRUCTION,
        context: description,
        schema: { type: "object", properties: { svg: { type: "string" } }, required: ["svg"] },
      },
      "roster:icon",
      "roster",
      true,
      signal,
    )) as { svg: string };
    // Refusé par le cœur (pas un SVG) : comme une réponse sans dessin.
    const preview = await previewLook({ svg: answer.svg }).catch((error: unknown) => {
      reason = errorMessage(error);
      return null;
    });
    signal.throwIfAborted();
    if (preview?.glyph) return { ...preview, glyph: preview.glyph };
    if (preview) reason = notADrawing;
  }
  throw new Error(reason);
}
