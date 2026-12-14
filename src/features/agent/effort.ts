import { messages } from "../../i18n";

/** Libellés des niveaux d’effort annoncés par les CLI ; un niveau inconnu garde son identifiant. */
export function effortLabel(effort: string): string {
  const labels: Record<string, string> = messages().agent.efforts;
  return Object.hasOwn(labels, effort) ? labels[effort] : effort;
}
