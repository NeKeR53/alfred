/**
 * Consignes d’une fiche, règle par règle : une ligne de liste ou un paragraphe est une règle. Le texte garde sa forme
 * (puces, numéros, lignes vides, blocs de code) : seule la règle touchée change.
 */
interface RuleBlock {
  /** Lignes vides avant la règle. */
  blank: number;
  /** « - », « 1. » ; vide pour un paragraphe. */
  marker: string;
  text: string;
}

const BULLET = /^(\s?(?:[-*+]|\d+[.)])\s+)(.*)$/;
const FENCE = /^\s*(?:```|~~~)/;

export function ruleBlocks(instructions: string): RuleBlock[] {
  const blocks: RuleBlock[] = [];
  let current: RuleBlock | undefined;
  let blank = 0;
  let fenced = false;
  for (const line of instructions.trim().split("\n")) {
    const fence = FENCE.test(line);
    if (!fenced && !line.trim()) {
      current = undefined;
      blank += 1;
      continue;
    }
    const bullet = fenced ? null : BULLET.exec(line);
    if (current && !bullet) current.text += `\n${line}`;
    else {
      current = { blank, marker: bullet?.[1] ?? "", text: bullet ? (bullet[2] ?? "") : line };
      blocks.push(current);
      blank = 0;
    }
    if (fence) fenced = !fenced;
  }
  return blocks;
}

const joined = (blocks: readonly RuleBlock[]) =>
  blocks.map(({ blank, marker, text }, rank) => `${rank ? "\n".repeat(blank + 1) : ""}${marker}${text}`).join("");

/** Puce d’une règle ajoutée : celle de la dernière, au numéro suivant. */
const nextMarker = (last: RuleBlock | undefined) =>
  last ? last.marker.replace(/\d+/, (rank) => String(Number(rank) + 1)) : "- ";

/** Consignes après une règle modifiée, retirée ou ajoutée à la fin (`ProfilePanel.Rules` rend la liste entière). */
export function withRules(instructions: string, rules: readonly string[]): string {
  const blocks = ruleBlocks(instructions);
  if (rules.length < blocks.length) {
    const gone = blocks.findIndex((block, rank) => block.text !== rules[rank]);
    // La règle suivante prend sa place : elle garde la ligne vide qui la séparait du texte d’avant.
    const above = blocks[gone]?.blank ?? 0;
    return joined(
      blocks.flatMap((block, rank) => {
        if (rank === gone) return [];
        return [rank === gone + 1 ? { ...block, blank: Math.max(block.blank, above) } : block];
      }),
    );
  }
  const last = blocks.at(-1);
  const added = { blank: last && !last.marker ? 1 : 0, marker: nextMarker(last) };
  return joined(rules.map((text, rank) => ({ ...(blocks[rank] ?? added), text })));
}
