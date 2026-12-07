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
  validate,
  validationMessage,
} from "../automations/model";
import { automationsStore } from "../automations/store";
import { actOnJob } from "../jobs/store";
import { openModuleSettings } from "../settings/open";
import { errorMessage } from "../vault/api";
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
export async function runAutomation(automation: Automation) {
  try {
    const result = await runNow(automation);
    notify(
      result.ok
        ? { title: `${automation.name} : passage réussi`, tone: "success" }
        : { title: `${automation.name} : le passage a échoué`, description: result.error, tone: "error" },
    );
  } catch (failure) {
    notify({
      title: `${automation.name} : le passage n’a pas démarré`,
      description: errorMessage(failure),
      tone: "error",
    });
  }
}

/** Mise en pause ou reprise : l’état change tout de suite, et revient si le cœur refuse. */
async function toggle(automation: Automation) {
  const enabled = automation.status !== "active";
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
      title: enabled ? "L’automatisation n’a pas repris" : "L’automatisation n’a pas été mise en pause",
      description: errorMessage(failure),
      tone: "error",
    });
  }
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
  const { can } = automation;
  const ran = automation.lastRunAt !== null;
  return [
    {
      id: "validate",
      label: "Valider",
      primary: true,
      icon: icon(Check),
      isHidden: !can.validate,
      confirm: {
        title: `Valider « ${automation.name} » ?`,
        message: automation.source ? validationMessage(automation.source) : automation.action,
        confirmLabel: "Valider et activer",
      },
      onPress: () => attempt(() => validate(automation), "L’automatisation n’a pas été validée"),
    },
    {
      id: "run",
      label: ran ? "Relancer" : "Exécuter maintenant",
      icon: ran ? icon(RotateCcw) : icon(Play),
      isHidden: !can.run || can.validate,
      disabledReason: automation.running ? "Un passage est en cours." : undefined,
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
      label: "Ouvrir le journal",
      icon: icon(ScrollText),
      isHidden: !handlers.openJournal,
      onPress: () => handlers.openJournal?.(),
    },
    {
      id: "toggle",
      label: automation.status === "active" ? "Mettre en pause" : "Reprendre",
      icon: automation.status === "active" ? icon(Pause) : icon(Play),
      isHidden: !can.toggle,
      onPress: () => toggle(automation),
    },
    {
      id: "edit",
      label: "Modifier",
      icon: icon(Pencil),
      isHidden: !can.edit || !handlers.edit,
      onPress: () => handlers.edit?.(),
    },
    {
      id: "conversation",
      label: "Ouvrir la dernière conversation",
      icon: icon(MessageSquare),
      isHidden: !automation.lastConversation,
      onPress: () => (automation.lastConversation ? openConversation(automation.lastConversation) : undefined),
    },
    {
      id: "copy-url",
      label: "Copier l’adresse",
      kind: "copy",
      isHidden: !can.secret,
      disabledReason: automation.url ? undefined : "Le serveur local est arrêté.",
      copyValue: automation.url ?? "",
      onPress: () => copied("Adresse copiée"),
    },
    {
      id: "copy-secret",
      label: "Copier le secret",
      kind: "copy",
      icon: icon(KeyRound),
      isHidden: !can.secret,
      copyValue: () => reported(async () => (await secretOf(automation)).secret, "Le secret n’a pas pu être lu"),
      onPress: () => copied("Secret copié"),
    },
    {
      id: "copy-curl",
      label: "Copier la commande curl",
      kind: "copy",
      isHidden: !can.secret,
      copyValue: () =>
        reported(async () => {
          const { secret, url } = await secretOf(automation);
          return curlCommand(url ?? automation.url ?? "", secret);
        }, "Le secret n’a pas pu être lu"),
      onPress: () => copied("Commande copiée"),
    },
    {
      id: "rotate",
      label: "Régénérer le secret",
      icon: icon(KeyRound),
      isHidden: !can.secret,
      confirm: {
        title: `Régénérer le secret de « ${automation.name} » ?`,
        message: "L’ancien secret cesse aussitôt de valoir : l’appelant sera refusé tant qu’il n’a pas le nouveau.",
        confirmLabel: "Régénérer",
      },
      onPress: () =>
        attempt(async () => {
          await rotateSecret(automation);
          notify({ title: "Secret régénéré", description: "Copiez-le chez l’appelant.", tone: "success" });
        }, "Le secret n’a pas été régénéré"),
    },
    {
      id: "module",
      label: "Ouvrir la fiche du module",
      icon: icon(Boxes),
      isHidden: !automation.module,
      onPress: () => (automation.module ? openModuleSettings(automation.module) : undefined),
    },
    {
      id: "remove",
      label: "Supprimer",
      icon: icon(Trash2),
      danger: true,
      isHidden: !can.remove,
      confirm: {
        title: `Supprimer « ${automation.name} » ?`,
        message: "Elle ne partira plus. Son historique reste au Journal.",
        confirmLabel: "Supprimer",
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
        }, "L’automatisation n’a pas été supprimée");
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
  const journal: Action = {
    id: "journal",
    label: "Ouvrir le journal",
    icon: icon(ScrollText),
    isHidden: !item.journal,
    onPress: () => handlers.openJournal(item),
  };
  const fiche = (module: string | null): Action => ({
    id: "module",
    label: "Ouvrir la fiche du module",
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
        label: job.status === "running" ? "Arrêter" : "Annuler",
        icon: icon(Square, true),
        isHidden: !live,
        disabledReason: job.cancelRequested ? "L’arrêt est demandé." : undefined,
        confirm: {
          title: `Arrêter « ${job.title} » ?`,
          message: "Elle s’arrête après l’étape en cours.",
          confirmLabel: "Arrêter",
        },
        onPress: () => attempt(() => actOnJob("*", job, "jobs.cancel"), "La tâche n’a pas été arrêtée"),
      },
      {
        id: "resume",
        label: "Reprendre",
        icon: icon(RotateCcw),
        isHidden: job.status !== "failed",
        onPress: () => attempt(() => actOnJob("*", job, "jobs.resume"), "La tâche n’a pas repris"),
      },
      journal,
      fiche(job.module),
      {
        id: "remove",
        label: "Retirer",
        icon: icon(Trash2),
        danger: true,
        isHidden: live,
        confirm: {
          title: `Retirer « ${job.title} » ?`,
          message: "Elle disparaît du suivi. Son historique reste au Journal.",
        },
        onPress: () => attempt(() => actOnJob("*", job, "jobs.remove"), "La tâche n’a pas été retirée"),
      },
    ];
  }
  if (item.sync) {
    const module = item.sync.module;
    return [
      {
        id: "sync",
        label: "Synchroniser maintenant",
        icon: icon(RotateCcw),
        onPress: async () => {
          handlers.starting(item, true);
          try {
            await attempt(() => invoke("teamSync.run", { module }), "La synchronisation a échoué");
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
      { id: "review", label: "Relire", primary: true, onPress: () => handlers.review(item) },
      {
        id: "conversation",
        label: "Ouvrir la conversation d’origine",
        icon: icon(MessageSquare),
        onPress: () => (item.script ? openConversation(item.script.conversation) : undefined),
      },
      fiche(item.module),
    ];
  if (item.refresher)
    return [
      { id: "freshness", label: "Régler la fraîcheur", icon: icon(Timer), onPress: () => handlers.freshness(item) },
      fiche(item.module),
    ];
  return [];
}
