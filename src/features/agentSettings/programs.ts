/** Claude Code, Codex et OpenCode en cartes : la même dans Modèles et dans Premiers pas. */
import type { Hue, ProgramCard } from "socle-ui";
import type { Provider } from "../../lib/harnessTypes";
import { openExternal } from "../../lib/native";
import type { Probe } from "../agent/api";
import { PROVIDER_LABEL } from "../agent/api";

/** Ce que l’utilisateur fait hors d’Alfred : prendre le programme, puis s’y connecter dans un terminal. */
const PROGRAMS: Record<Provider, { site: string; login: string; hue: Hue; letter: string }> = {
  claude: {
    site: "https://claude.com/product/claude-code",
    login: "claude auth login",
    hue: "orange",
    letter: "C",
  },
  codex: { site: "https://developers.openai.com/codex/cli", login: "codex login", hue: "steel", letter: "X" },
  opencode: { site: "https://opencode.ai", login: "opencode auth login", hue: "violet", letter: "O" },
};

/** Le numéro seul : « codex-cli 0.169.0 » ou « 2.1.3 (Claude Code) » donnent « 0.169.0 » et « 2.1.3 ». */
export function versionNumber(raw: string | null | undefined): string | undefined {
  if (!raw) return undefined;
  return raw.match(/\d+(?:\.\d+)+(?:[-+][\w.]+)?/)?.[0] ?? raw.trim();
}

/** Ce que dit la dernière vérification ; pendant une nouvelle, celle d’avant reste affichée. */
export function stateOf(probe: Probe | undefined): Pick<ProgramCard, "state" | "version"> {
  const known = probe?.status === "loading" ? probe.known : probe;
  if (!known || known.status === "loading") return { state: "checking" };
  if (known.status === "error") return { state: "unreachable" };
  if (!known.value.installed) return { state: "missing" };
  if (known.value.loggedIn === false) return { state: "setup" };
  return { state: "ready", version: versionNumber(known.value.version) };
}

/** Un harnais : son état et, tant qu’il n’est pas prêt, la seule chose à faire. */
export function programCard(provider: Provider, probe: Probe | undefined, check: () => Promise<void>): ProgramCard {
  const { site, login, hue, letter } = PROGRAMS[provider];
  return {
    id: provider,
    label: PROVIDER_LABEL[provider],
    icon: letter,
    hue,
    ...stateOf(probe),
    command: login,
    onOpenSite: () => void openExternal(site),
    onCheck: check,
  };
}
