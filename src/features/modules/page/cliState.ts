import type { useT } from "../../../i18n";
import type { ModuleCli } from "../store";

/**
 * L’état d’un outil en une ligne de texte, sans pastille : sa version et son chemin quand tout va bien ; sinon ce qui
 * manque d’abord (« Trop ancien : 0.3.1, attendu >=0.4 », « Introuvable. Installation : … »). L’attente de version ne se
 * montre que si elle n’est pas satisfaite.
 */
export function stateText(m: ReturnType<typeof useT>["modules"]["settings"], tool: ModuleCli): string {
  const where = tool.path ?? "";
  switch (tool.state) {
    case "missing":
      return tool.install ? m.cliInstallWith(tool.install) : m.cliNotFound;
    case "outdated":
      return [m.cliOutdated(tool.version ?? "", tool.expected ?? ""), where].filter(Boolean).join(" · ");
    case "unknownVersion":
      return [m.cliState.unknownVersion, where].filter(Boolean).join(" · ");
    default:
      return [tool.version ?? "", where].filter(Boolean).join(" · ");
  }
}
