/**
 * Réglages d’un agent faits sur sa fiche, à droite de sa conversation : chacun part tout de suite et seul. Le cœur garde
 * les champs absents (`roster.save`), donc deux réglages qui se suivent ne s’effacent pas. L’écran change avant la
 * réponse ; refusé, il revient et le dit.
 */
import { create } from "zustand";
import { messages } from "../../../i18n";
import { withCronTime } from "../../../lib/cronTime";
import { errorMessage } from "../../../lib/errors";
import { invoke } from "../../../lib/native";
import { notify } from "../../../shell/notifications";
import { type AutomationItem, saveAutomation } from "../../automations/api";
import { automationsStore } from "../../automations/store";
import type { FolderDraft } from "../../roster/AgentFolders";
import { type RosterAgent, rosterStore } from "../../roster/store";
import { type Provider, usableProvider } from "../harness";
import { useAgents } from "../store";

export type CardPatch = Partial<
  Pick<
    RosterAgent,
    "hue" | "mission" | "instructions" | "skills" | "modules" | "autonomy" | "provider" | "model" | "effort"
  >
>;

/** Change l’écran, puis enregistre. Refusé : la fiche revient, un message le dit, et la réponse est `false`. */
async function writeCard(id: string, patch: CardPatch): Promise<boolean> {
  const undo = rosterStore.patch((list) => ({
    ...list,
    agents: list.agents.map((agent) => (agent.id === id ? { ...agent, ...patch } : agent)),
  }));
  try {
    await invoke("roster.save", { id, existing: true, ...patch });
    return true;
  } catch (error) {
    undo();
    // Un autre réglage est peut-être passé depuis : la fiche enregistrée fait foi.
    void rosterStore.refresh();
    notify({ title: messages().agentPanel.card.notSaved, description: errorMessage(error), tone: "error" });
    return false;
  }
}

/** Une saisie sur place. Rejetée si le cœur refuse : elle reste alors ouverte, avec son texte. */
export async function saveCard(id: string, patch: CardPatch): Promise<void> {
  if (!(await writeCard(id, patch))) throw new Error(messages().agentPanel.card.notSaved);
}

/** Un choix dans un menu. */
export const chooseOnCard = (id: string, patch: CardPatch) => void writeCard(id, patch);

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
export async function chooseHarness(id: string, provider: Provider | null, model: string | null, threadId?: string) {
  if (!(await writeCard(id, { provider, model, effort: null }))) return;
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
}

/**
 * Heures choisies sur l’échelle, tant que leur envoi dure (automatisation → cron). La fiche les montre à la place de
 * celles du cœur : une relecture entre deux envois ne ramène pas l’ancienne. Refusée, l’heure se retire.
 */
export const useChosenTimes = create<Record<string, string | undefined>>(() => ({}));

/** Envoie l’heure choisie, puis la dernière si elle a changé pendant l’envoi : une touche tenue n’en fait pas dix. */
async function sendTime(item: AutomationItem) {
  const chosen = () => useChosenTimes.getState()[item.id];
  let sent: string | undefined;
  try {
    for (let cron = chosen(); cron && cron !== sent; cron = chosen()) {
      await saveAutomation({
        id: item.id,
        name: item.name,
        action: item.action,
        trigger: { kind: "cron", cron },
        enabled: item.enabled,
        owner: item.ownerSet ?? null,
        ...(item.supervision ? { supervision: item.supervision } : {}),
      });
      sent = cron;
    }
    const trigger = { kind: "cron" as const, cron: sent ?? "" };
    automationsStore.patch((data) => ({
      ...data,
      automations: data.automations.map((known) => (known.id === item.id ? { ...known, trigger } : known)),
    }));
  } catch (error) {
    void automationsStore.refresh();
    notify({ title: messages().agentPanel.card.timeNotSaved, description: errorMessage(error), tone: "error" });
  } finally {
    useChosenTimes.setState({ [item.id]: undefined });
  }
}

/** Nouvelle heure d’une automatisation, réglée sur l’échelle : ses jours et le reste ne changent pas. */
export function changeAutomationTime(item: AutomationItem, time: string) {
  if (item.trigger.kind !== "cron") return;
  const sending = useChosenTimes.getState()[item.id] !== undefined;
  useChosenTimes.setState({ [item.id]: withCronTime(item.trigger.cron, time) });
  if (!sending) void sendTime(item);
}
