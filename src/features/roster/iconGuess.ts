/**
 * Icône du métier d’un agent sans icône choisie (AP-52) : la même règle que le cœur (`Definition::icon`), lue dans son
 * nom puis sa mission. La fiche la montre pendant la saisie ; le cœur reste le seul à la donner ensuite.
 */
import choices from "./agentIcons.json";

export function guessIcon(name: string, mission: string): string {
  for (const text of [name.toLowerCase(), mission.toLowerCase()]) {
    let best: { at: number; name: string } | undefined;
    for (const choice of choices) {
      const found = choice.words.map((word) => text.indexOf(word)).filter((at) => at >= 0);
      const at = Math.min(...found);
      if (found.length > 0 && (!best || at < best.at)) best = { at, name: choice.name };
    }
    if (best) return best.name;
  }
  return "bot";
}
