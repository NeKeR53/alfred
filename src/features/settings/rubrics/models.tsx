/** Réglages › Modèles : qui répond, puis ce qui voit, entend et cherche. */
import type { SettingsSection } from "socle-ui";
import { useAgentSections } from "../../agentSettings/AgentSettings";
import { useAiModelsSections } from "../../aiModels/AiModelsSettings";
import { useSecretModelsSection } from "../../aiModels/secretSettings";
import { useModelSourceSections } from "../../space/ModelSourceSection";

const ANSWER = ["harnesses", "defaults"];

/** Onglet Répondre : Claude Code, Codex et OpenCode, le modèle de chaque usage, et les modèles qui lisent les données secrètes. */
export function useAnswerSections(): SettingsSection[] {
  const secret = useSecretModelsSection();
  const agents = useAgentSections().filter((section) => ANSWER.includes(section.id));
  return [...agents, secret].map((section) => ({ ...section, advanced: false }));
}

/** Onglet Voir, entendre, chercher : où tourne chaque travail, la place prise, et d’où viennent les modèles. */
export function useSensesSections(): SettingsSection[] {
  const sections = useAiModelsSections();
  const source = useModelSourceSections();
  return [...sections, ...source];
}
