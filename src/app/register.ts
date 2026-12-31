/**
 * Les fonctionnalités s’inscrivent auprès de la coquille (`shell/slots.ts`) et des fonctionnalités d’en dessous
 * (`features/<nom>/slots.ts`). Importé avant tout rendu. Ce qui se charge à l’ouverture reste un `import()`.
 */
import { busyConversations, leaveConversations } from "../features/agent/leaving";
import { slots as agent } from "../features/agent/slots";
import { useRunningPassages } from "../features/agentPanel/passages";
import { slots as aiModels } from "../features/aiModels/slots";
import { useModules } from "../features/moduleStore/store";
import { stopTask } from "../features/pill/activities";
import { openAnnounced } from "../features/pill/announced";
import { enlargeMeeting } from "../features/pill/core";
import { useReadyServicesReload } from "../features/setup/useModuleSetup";
import { slots as space } from "../features/space/slots";
import { requestReveal } from "../features/vault/SecretReveal";
import { chooseKokoro } from "../features/voice/core";
import { slots as shell } from "../shell/slots";

shell.reveal = requestReveal;
shell.usePageReloads = useReadyServicesReload;
shell.fromMarketplace = (module) =>
  useModules.getState().overview?.find((known) => known.module === module)?.origin?.kind === "marketplace";

agent.loadActivity = () => import("../features/agentPanel/AgentActivity").then((m) => m.AgentActivity);
agent.loadProfile = () => import("../features/agentPanel/AgentProfile").then((m) => m.AgentProfile);
agent.useRunningPassages = useRunningPassages;
agent.stopTask = stopTask;
agent.openContent = openAnnounced;
agent.loadMeetingCard = () => import("../features/meetings/MeetingLive").then((m) => m.MeetingLiveView);
agent.enlargeMeeting = enlargeMeeting;

aiModels.chooseKokoro = chooseKokoro;
space.busyConversations = busyConversations;
space.leaveConversations = leaveConversations;
