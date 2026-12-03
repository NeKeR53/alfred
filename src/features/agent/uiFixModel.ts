/** Calcul du cadre tracé et du contexte joint par « Corriger un élément » (voir uiFix.tsx). */
import type { ResolvedPage } from "../../lib/types";
import type { PageRegion } from "../../shell/pageSnapshot";

/** Élément encadré : `page` dit dans quelle page il se trouve, `null` pour l’interface d’Alfred elle-même. */
export type FixRegion = PageRegion & { page?: string | null };

export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** Rectangle normalisé entre deux points, borné à l’image. */
export function rectBetween(
  start: { x: number; y: number },
  end: { x: number; y: number },
  bounds: { width: number; height: number },
): Rect {
  const clamp = (value: number, max: number) => Math.min(Math.max(value, 0), max);
  const x1 = clamp(Math.min(start.x, end.x), bounds.width);
  const y1 = clamp(Math.min(start.y, end.y), bounds.height);
  const x2 = clamp(Math.max(start.x, end.x), bounds.width);
  const y2 = clamp(Math.max(start.y, end.y), bounds.height);
  return { x: Math.round(x1), y: Math.round(y1), width: Math.round(x2 - x1), height: Math.round(y2 - y1) };
}

/** Bloc de contexte joint au message : où est l’élément, dans quel fichier, et ce qu’il contient. */
export function fixContext(
  page: Pick<ResolvedPage, "reference" | "module" | "id" | "title" | "agent">,
  shot: { width: number; height: number },
  rect: Rect | null,
  region: FixRegion | null,
  capture: string,
  brief = "",
): string {
  // Une page agent n’a pas de fichier : Alfred la dessine d’après sa déclaration.
  const where = page.agent
    ? `Page : ${page.reference} (« ${page.title} »), page agent sans fichier TSX : elle se change dans modules/${page.module}/module.json (champ \`agent\` de la page « ${page.id} »)`
    : `Page : ${page.reference} (« ${page.title} »), fichier modules/${page.module}/pages/${page.id}.tsx (et les fichiers qu’il importe)`;
  // Claude Code et OpenCode ne reçoivent que le chemin de l’image : sans consigne, ils ne l’ouvrent pas.
  const lines = rect
    ? [
        "La demande de l’utilisateur porte sur un élément précis, qu’il a encadré en rouge sur une capture de la fenêtre d’Alfred.",
        `Avant toute chose, ouvre et regarde cette capture : ${capture}`,
        "Repère l’élément dans le cadre rouge et dans le code avant de modifier quoi que ce soit ; ne touche pas au reste de la page sans nécessité.",
        "",
        where,
        `Cadre : x=${rect.x}, y=${rect.y}, ${rect.width} × ${rect.height} px, sur une fenêtre de ${shot.width} × ${shot.height} px.`,
        ...(region?.page === null
          ? [
              page.agent
                ? "L’élément encadré est dessiné par Alfred (conversation de la page, barre de gauche, en-tête ou panneau de droite). Ce qui vient de la page se change dans sa déclaration : consigne, fonctions, dossier, modèle, suggestions."
                : "L’élément encadré fait partie de l’interface d’Alfred (barre de gauche, en-tête ou panneau de droite), hors des pages.",
            ]
          : region?.page && region.page !== page.reference
            ? [`L’élément encadré se trouve dans la page ${region.page}.`]
            : []),
      ]
    : [
        "La demande de l’utilisateur porte sur la fenêtre d’Alfred telle qu’elle est affichée sur la capture jointe.",
        `Avant toute chose, ouvre et regarde cette capture : ${capture}`,
        "",
        where,
        `Capture de toute la fenêtre (${shot.width} × ${shot.height} px).`,
      ];
  if (region?.path.length)
    lines.push("", "Conteneur des éléments encadrés, du plus large au plus précis :", ...region.path);
  if (region?.text) {
    lines.push("", "Éléments sous le cadre, tels que l’utilisateur les voit :", region.text);
    if (region.truncated) lines.push("(liste tronquée)");
  }
  lines.push(
    "",
    `Une fois la correction faite : un seul \`alfred check --module ${page.module}\`, puis une seule capture (page_screenshot) si le changement se voit à l’écran. Pas de page_logs ni de page_snapshot en plus : le check rend erreurs et journal.`,
  );
  if (brief) lines.push("", brief);
  return lines.join("\n");
}
