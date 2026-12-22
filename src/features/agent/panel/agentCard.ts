/**
 * Réglages d’un agent faits sur sa fiche, à droite de sa conversation : chacun part tout de suite et seul. Le cœur garde
 * les champs absents (`roster.save`), donc deux réglages qui se suivent ne s’effacent pas. L’écran change avant la
 * réponse ; refusé, il revient et le dit.
 */
import { messages } from "../../../i18n";
import { errorMessage } from "../../../lib/errors";
import { invoke } from "../../../lib/native";
import { notify } from "../../../shell/notifications";
import { type AutomationItem, saveAutomation } from "../../automations/api";
import { automationsStore } from "../../automations/store";
import type { FolderDraft } from "../../roster/AgentFolders";
import { type RosterAgent, rosterStore } from "../../roster/store";
import { type Provider, usableProvider } from "../harness";
import { useAgents } from "../store";
import { withCronTime } from "./cronTime";

export type CardPatch = Partial<
  Pick<
    RosterAgent,
    "hue" | "mission" | "instructions" | "skills" | "modules" | "autonomy" | "provider" | "model" | "effort"
  >
>;

/** Rejetée si le cœur refuse : une saisie sur place reste alors ouverte, avec son texte. */
export async function saveCard(id: string, patch: CardPatch): Promise<void> {
  const undo = rosterStore.patch((list) => ({
    ...list,
    agents: list.agents.map((agent) => (agent.id === id ? { ...agent, ...patch } : agent)),
  }));
  try {
    await invoke("roster.save", { id, existing: true, ...patch });
  } catch (error) {
    undo();
    // Un autre réglage est peut-être passé depuis : la fiche enregistrée fait foi.
    void rosterStore.refresh();
    notify({ title: messages().agentPanel.card.notSaved, description: errorMessage(error), tone: "error" });
    throw error;
  }
}

/** Un choix dans un menu : son échec est déjà dit par `saveCard`. */
export const chooseOnCard = (id: string, patch: CardPatch) => void saveCard(id, patch).catch(() => undefined);

/**
 * Dossiers de l’agent : la liste entière, gardée sur ce poste, hors de sa fiche (AP-16). Rejetée si le cœur refuse :
 * l’appelant remet la liste d’avant.
 */
export async function saveFolders(id: string, folders: readonly FolderDraft[]): Promise<void> {
  try {
    await invoke("roster.save", {
      id,
      existing: true,
      folders: folders.map(({ path, writable }) => ({ path, writable })),
    });
  } catch (error) {
    notify({ title: messages().agentPanel.card.notSaved, description: errorMessage(error), tone: "error" });
    throw error;
  }
}

/**
 * Harnais et modèle de l’agent. Son fil les prend aussi : c’est sa seule conversation, et l’utilisateur verrait sinon un
 * réglage sans effet. Comme sous la saisie, un autre harnais ne peut pas reprendre la session.
 */
export function chooseHarness(id: string, provider: Provider | null, model: string | null, threadId?: string) {
  saveCard(id, { provider, model, effort: null }).then(
    () => {
      const { headers, loaded, defaults, update } = useAgents.getState();
      const thread = threadId ? (loaded[threadId] ?? headers.find((header) => header.id === threadId)) : undefined;
      if (!thread) return;
      const next = provider ?? usableProvider(defaults.provider);
      update(thread.id, {
        provider: next,
        model: model ?? undefined,
        effort: undefined,
        ...(next !== thread.provider ? { sessionId: undefined } : {}),
      });
    },
    () => undefined,
  );
}

/** Attente après la dernière heure choisie : une touche tenue n’enregistre qu’une fois. */
export const TIME_DELAY = 500;
const pending = new Map<string, ReturnType<typeof setTimeout>>();

/** Nouvelle heure d’une automatisation, réglée sur l’échelle : ses jours et le reste ne changent pas. */
export function changeAutomationTime(item: AutomationItem, time: string) {
  if (item.trigger.kind !== "cron") return;
  const trigger = { kind: "cron" as const, cron: withCronTime(item.trigger.cron, time) };
  automationsStore.patch((data) => ({
    ...data,
    automations: data.automations.map((known) => (known.id === item.id ? { ...known, trigger } : known)),
  }));
  clearTimeout(pending.get(item.id));
  pending.set(
    item.id,
    setTimeout(() => {
      pending.delete(item.id);
      saveAutomation({
        id: item.id,
        name: item.name,
        action: item.action,
        trigger,
        enabled: item.enabled,
        owner: item.ownerSet ?? null,
        ...(item.supervision ? { supervision: item.supervision } : {}),
      }).catch((error: unknown) => {
        void automationsStore.refresh();
        notify({ title: messages().agentPanel.card.timeNotSaved, description: errorMessage(error), tone: "error" });
      });
    }, TIME_DELAY),
  );
}
