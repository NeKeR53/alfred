/**
 * Actions d’un élément suivi, décrites par des données (`Action` de socle-ui) : le bloc du Suivi les place (zone
 * `section` : une action à texte, deux icônes, le reste dans « … »), la fiche d’un module les reprend pour ses
 * automatisations. Une action ne relit rien : elle attend l’événement que le cœur émet (`domainStore.ts`).
 */
import {
  Boxes,
  Check,
  KeyRound,
  MessageSquare,
  MessageSquareReply,
  Pause,
  Pencil,
  Play,
  RotateCcw,
  ScrollText,
  Square,
  Timer,
  Trash2,
} from "lucide-react";
import type { Action } from "socle-ui";
import { messages } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { openConversation } from "../automations/agentRuns";
import {
  type Automation,
  curlCommand,
  remove,
  rotateSecret,
  runNow,
  secretOf,
  setEnabled,
  stopRun,
  validate,
  validationMessage,
} from "../automations/model";
import { automationsStore } from "../automations/store";
import { resumeWithAgent } from "../automations/supervision";
import { actOnJob } from "../jobs/store";
import { openModuleSettings } from "../settings/open";
import type { Tracked } from "./track";

const icon = (Icon: typeof Play, filled = false) => (
  <Icon size={16} aria-hidden="true" {...(filled ? { fill: "currentColor" } : {})} />
);

async function attempt(work: () => Promise<unknown>, failed: string) {
  try {
    await work();
  } catch (failure) {
    notify({ title: failed, description: errorMessage(failure), tone: "error" });
  }
}

/**
 * Texte d’une copie (`kind: "copy"`, D-499) : le socle copie et montre « Copié ». Une lecture qui échoue est signalée,
 * puis relancée pour que rien ne soit copié : `PageSection` n’a pas d’`onActionError`.
 */
async function reported(read: () => Promise<string>, failed: string): Promise<string> {
  try {
    return await read();
  } catch (failure) {
    notify({ title: failed, description: errorMessage(failure), tone: "error" });
    throw failure;
  }
}

/** Appelée après la copie : dans le menu « … », qui se ferme, « Copié » ne se verrait pas. */
function copied(title: string) {
  notify({ title, tone: "success" });
}

/** Exécute une automatisation maintenant et dit le résultat. */
async function runAutomation(automation: Automation) {
  const t = messages().activity.actions;
  try {
    const result = await runNow(automation);
    // Arrêté par l’utilisateur : ni réussi, ni échoué.
    if (result.ok && result.stopped) return;
    notify(
      result.ok
        ? { title: t.runSucceeded(automation.name), tone: "success" }
        : { title: t.runFailed(automation.name), description: result.error, tone: "error" },
    );
  } catch (failure) {
    notify({
      title: t.runNotStarted(automation.name),
      description: errorMessage(failure),
      tone: "error",
    });
  }
}

/** Mise en pause ou reprise : l’état change tout de suite, et revient si le cœur refuse. */
const toggle = (automation: Automation) => setAutomationEnabled(automation, automation.status !== "active");

/** Active ou met en pause : l’état change tout de suite, revient et le dit si le cœur refuse. */
async function setAutomationEnabled(automation: Automation, enabled: boolean) {
  const rollback = automationsStore.patch((data) =>
    automation.origin === "space"
      ? {
          ...data,
          automations: data.automations.map((item) =>
            item.id === automation.id ? { ...item, enabled, status: enabled ? "active" : "paused" } : item,
          ),
        }
      : {
          ...data,
          schedules: data.schedules.map((item) =>
            `${item.module}/${item.id}` === automation.id ? { ...item, enabled } : item,
          ),
        },
  );
  try {
    await setEnabled(automation, enabled);
  } catch (failure) {
    rollback();
    notify({
      title: enabled ? messages().activity.actions.notResumed : messages().activity.actions.notPaused,
      description: errorMessage(failure),
      tone: "error",
    });
  }
}

/** Applique ou refuse la correction proposée par la revue (A-29) ; le cœur émet `automations:changed`. */
function decideProposal(automation: Automation, apply: boolean) {
  const t = messages().automations.supervision;
  return attempt(
    async () => {
      await invoke(apply ? "automations.applyProposal" : "automations.declineProposal", { id: automation.id });
      if (apply) notify({ title: t.proposalApplied, tone: "success" });
    },
    apply ? t.proposalNotApplied : t.proposalNotDeclined,
  );
}

export interface AutomationHandlers {
  /** Ouvre l’Historique sur ses passages. */
  openJournal?: () => void;
  /** Ouvre son formulaire (automatisation de l’espace). */
  edit?: () => void;
  /** Un passage lancé à la main est en attente de réponse. */
  starting?: (busy: boolean) => void;
}

/** Les actions d’une automatisation, les mêmes quelle que soit sa source. */
export function automationActions(automation: Automation, handlers: AutomationHandlers = {}): Action[] {
  const t = messages().activity.actions;
  const s = messages().automations.supervision;
  const { can } = automation;
  const ran = automation.lastRunAt !== null;
  const proposal = automation.source?.proposal;
  return [
    {
      id: "apply-proposal",
      label: s.applyProposal,
      primary: !can.validate,
      icon: icon(Check),
      isHidden: !proposal || can.validate,
      confirm: proposal
        ? {
            title: s.applyTitle(automation.name),
            message: s.applyMessage(proposal.reason, proposal.summary),
            confirmLabel: s.applyProposal,
          }
        : undefined,
      onPress: () => decideProposal(automation, true),
    },
    {
      id: "decline-proposal",
      label: s.declineProposal,
      isHidden: !proposal || can.validate,
      onPress: () => decideProposal(automation, false),
    },
    {
      id: "validate",
      label: t.validate,
      primary: true,
      icon: icon(Check),
      isHidden: !can.validate,
      confirm: {
        title: t.validateTitle(automation.name),
        message: automation.source ? validationMessage(automation.source) : automation.action,
        confirmLabel: t.validateConfirm,
      },
      onPress: () => attempt(() => validate(automation), t.notValidated),
    },
    {
      // Le passage en cours s’arrête d’ici aussi (AP-81). Un passage de module n’a pas d’arrêt dans le cœur.
      id: "stop",
      label: t.stop,
      icon: icon(Square, true),
      isHidden: !automation.running || automation.origin !== "space",
      onPress: () => attempt(() => stopRun(automation), t.runNotStopped),
    },
    {
      id: "run",
      label: ran ? t.rerun : t.runNow,
      icon: ran ? icon(RotateCcw) : icon(Play),
      isHidden: !can.run || can.validate,
      disabledReason: automation.running ? t.runInProgress : undefined,
      onPress: async () => {
        handlers.starting?.(true);
        try {
          await runAutomation(automation);
        } finally {
          handlers.starting?.(false);
        }
      },
    },
    {
      id: "journal",
      label: t.openJournal,
      icon: icon(ScrollText),
      isHidden: !handlers.openJournal,
      onPress: () => handlers.openJournal?.(),
    },
    {
      id: "toggle",
      label: automation.status === "active" ? t.pause : t.resume,
      icon: automation.status === "active" ? icon(Pause) : icon(Play),
      isHidden: !can.toggle,
      onPress: () => toggle(automation),
    },
    {
      id: "edit",
      label: t.edit,
      icon: icon(Pencil),
      isHidden: !can.edit || !handlers.edit,
      onPress: () => handlers.edit?.(),
    },
    {
      // A-31 : le fil du responsable s’ouvre avec le compte rendu du dernier passage.
      id: "resume",
      label: s.resumeWithAgent,
      icon: icon(MessageSquareReply),
      isHidden: automation.origin !== "space" || !ran,
      onPress: () => resumeWithAgent(automation.id),
    },
    {
      id: "conversation",
      label: t.openLastConversation,
      icon: icon(MessageSquare),
      isHidden: !automation.lastConversation,
      onPress: () => (automation.lastConversation ? openConversation(automation.lastConversation) : undefined),
    },
    {
      id: "copy-url",
      label: t.copyUrl,
      kind: "copy",
      isHidden: !can.secret,
      disabledReason: automation.url ? undefined : t.serverStopped,
      copyValue: automation.url ?? "",
      onPress: () => copied(t.urlCopied),
    },
    {
      id: "copy-secret",
      label: t.copySecret,
      kind: "copy",
      icon: icon(KeyRound),
      isHidden: !can.secret,
      copyValue: () => reported(async () => (await secretOf(automation)).secret, t.secretUnreadable),
      onPress: () => copied(t.secretCopied),
    },
    {
      id: "copy-curl",
      label: t.copyCurl,
      kind: "copy",
      isHidden: !can.secret,
      copyValue: () =>
        reported(async () => {
          const { secret, url } = await secretOf(automation);
          return curlCommand(url ?? automation.url ?? "", secret);
        }, t.secretUnreadable),
      onPress: () => copied(t.commandCopied),
    },
    {
      id: "rotate",
      label: t.rotate,
      icon: icon(KeyRound),
      isHidden: !can.secret,
      confirm: {
        title: t.rotateTitle(automation.name),
        message: t.rotateMessage,
        confirmLabel: t.rotateConfirm,
      },
      onPress: () =>
        attempt(async () => {
          await rotateSecret(automation);
          notify({ title: t.rotated, description: t.rotatedDescription, tone: "success" });
        }, t.notRotated),
    },
    {
      id: "module",
      label: t.openModule,
      icon: icon(Boxes),
      isHidden: !automation.module,
      onPress: () => (automation.module ? openModuleSettings(automation.module) : undefined),
    },
    {
      id: "remove",
      label: t.delete,
      icon: icon(Trash2),
      danger: true,
      isHidden: !can.remove,
      confirm: {
        title: t.deleteTitle(automation.name),
        message: t.deleteMessage,
        confirmLabel: t.delete,
      },
      onPress: () => {
        const rollback = automationsStore.patch((data) => ({
          ...data,
          automations: data.automations.filter((item) => item.id !== automation.id),
        }));
        return attempt(async () => {
          try {
            await remove(automation);
          } catch (failure) {
            rollback();
            throw failure;
          }
        }, t.notDeleted);
      },
    },
  ];
}

export interface TrackHandlers {
  openJournal: (item: Tracked) => void;
  edit: (item: Tracked) => void;
  review: (item: Tracked) => void;
  freshness: (item: Tracked) => void;
  starting: (item: Tracked, busy: boolean) => void;
}

/** Les actions d’un bloc du Suivi. */
export function trackActions(item: Tracked, handlers: TrackHandlers): Action[] {
  const t = messages().activity.actions;
  const journal: Action = {
    id: "journal",
    label: t.openJournal,
    icon: icon(ScrollText),
    isHidden: !item.journal,
    onPress: () => handlers.openJournal(item),
  };
  const fiche = (module: string | null): Action => ({
    id: "module",
    label: t.openModule,
    icon: icon(Boxes),
    isHidden: !module,
    onPress: () => (module ? openModuleSettings(module) : undefined),
  });
  if (item.automation)
    return automationActions(item.automation, {
      openJournal: () => handlers.openJournal(item),
      edit: () => handlers.edit(item),
      starting: (busy) => handlers.starting(item, busy),
    });
  if (item.job) {
    const job = item.job;
    const live = job.status === "queued" || job.status === "running";
    return [
      {
        id: "stop",
        label: job.status === "running" ? t.stop : t.cancel,
        icon: icon(Square, true),
        isHidden: !live,
        disabledReason: job.cancelRequested ? t.stopRequested : undefined,
        confirm: {
          title: t.stopTitle(job.title),
          message: t.stopMessage,
          confirmLabel: t.stop,
        },
        onPress: () => attempt(() => actOnJob("*", job, "jobs.cancel"), t.notStopped),
      },
      {
        id: "resume",
        label: t.resume,
        icon: icon(RotateCcw),
        isHidden: job.status !== "failed",
        onPress: () => attempt(() => actOnJob("*", job, "jobs.resume"), t.jobNotResumed),
      },
      journal,
      fiche(job.module),
      {
        id: "remove",
        label: t.withdraw,
        icon: icon(Trash2),
        danger: true,
        isHidden: live,
        confirm: {
          title: t.withdrawTitle(job.title),
          message: t.withdrawMessage,
        },
        onPress: () => attempt(() => actOnJob("*", job, "jobs.remove"), t.notWithdrawn),
      },
    ];
  }
  if (item.sync) {
    const module = item.sync.module;
    return [
      {
        id: "sync",
        label: t.syncNow,
        icon: icon(RotateCcw),
        onPress: async () => {
          handlers.starting(item, true);
          try {
            await attempt(() => invoke("teamSync.run", { module }), t.syncFailed);
          } finally {
            handlers.starting(item, false);
          }
        },
      },
      journal,
      fiche(module),
    ];
  }
  if (item.script)
    return [
      { id: "review", label: t.review, primary: true, onPress: () => handlers.review(item) },
      {
        id: "conversation",
        label: t.openOriginConversation,
        icon: icon(MessageSquare),
        onPress: () => (item.script ? openConversation(item.script.conversation) : undefined),
      },
      fiche(item.module),
    ];
  if (item.refresher)
    return [
      { id: "freshness", label: t.setFreshness, icon: icon(Timer), onPress: () => handlers.freshness(item) },
      fiche(item.module),
    ];
  return [];
}
