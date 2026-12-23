/**
 * Les actions d’un module, communes à sa ligne (Mes modules, Installés) et à son panneau de détail : publier, mettre à
 * jour, fusionner, scinder, exporter, retirer… et les fenêtres qu’elles ouvrent. Le hook rend les actions et les
 * fenêtres ; l’écran qui l’utilise place les fenêtres une fois.
 */
import { Download, Settings2, SquareArrowOutUpRight, Upload } from "lucide-react";
import { type ReactNode, useState } from "react";
import type { Action } from "socle-ui";
import { messages, useT } from "../../../i18n";
import { errorMessage } from "../../../lib/errors";
import type { ModuleSummary, Snapshot } from "../../../lib/types";
import { canWriteTo } from "../../../shell/creatorAccess";
import { notify } from "../../../shell/notifications";
import { useShell } from "../../../shell/store";
import { openModuleSettings } from "../../settings/open";
import { openOnboarding } from "../../setup/Onboarding";
import { exportModuleData } from "../../space/moduleData";
import type { ModuleUpdate } from "../api";
import { PublishDialog, PublishManyDialog, UninstallDialog, UpdateAllDialog, UpdateDialog } from "../dialogs";
import { MergeDialog, modulePages, SplitDialog } from "../reorganize";
import { type ModuleOverview, moduleActions, useModules } from "../store";
import { ShareLinkDialog } from "./dialogs";
import { closeModule, openModules } from "./open";

const icon = { size: 16, "aria-hidden": true } as const;
const NO_MODULES: ModuleSummary[] = [];

type Opened =
  | { kind: "update"; module: string }
  | { kind: "uninstall" | "publish" | "merge" | "split" | "share"; module: ModuleSummary }
  | { kind: "updateAll" }
  | { kind: "publishMany" };

/** Ouvre la première section d’un module : celle du menu, sinon celle qui en est masquée. */
export function openSectionOf(snapshot: Snapshot | null | undefined, module: string): (() => void) | undefined {
  const own = snapshot?.sections.filter((candidate) => candidate.module === module) ?? [];
  const section = own.find((candidate) => !candidate.hidden) ?? own[0];
  if (!section) return undefined;
  return () => useShell.getState().setView({ kind: "section", id: section.id });
}

/** Un module se publie s’il est fait ici, ou modifié après son import. */
function canPublish(module: ModuleOverview): boolean {
  return module.origin.kind !== "marketplace" || module.origin.edited;
}

/** Rien à lire avant : ni accord, ni changement fait ici, ni accès en plus. */
const isPlain = (update: ModuleUpdate) =>
  !update.major &&
  !update.approval?.length &&
  !update.locallyModified &&
  !update.edited &&
  !update.changes.newAccesses.length;

async function applyUpdate(update: ModuleUpdate, replaceChanges: boolean) {
  const result = await moduleActions.update(update.module, replaceChanges, update.available ?? undefined);
  notify({
    title: messages().modules.skillsTab.updated(update.name),
    description: `v${result.from} → v${result.to}`,
    tone: "success",
  });
}

export interface ModuleMenu {
  /** L’action principale : finir la configuration, mettre à jour, ou publier. */
  primary: (module: ModuleOverview) => Action | null;
  /** Les actions du menu « … », sans la principale. */
  menu: (module: ModuleOverview) => Action[];
  /** Les icônes de la page du module : sa page d’usage dans Réglages, sa première page. */
  icons: (module: ModuleOverview) => Action[];
  /** Met à jour ; ce qui demande un accord se lit d’abord dans sa fenêtre. */
  update: (update: ModuleUpdate) => Promise<void>;
  uninstall: (module: ModuleSummary) => void;
  share: (module: ModuleSummary) => void;
  publishMany: () => void;
  updateAll: () => void;
  dialogs: ReactNode;
}

export function useModuleMenu(): ModuleMenu {
  const t = useT();
  const m = t.modules.installed;
  const updates = useModules((state) => state.updates);
  const marketplaces = useModules((state) => state.marketplaces);
  const access = useShell((state) => state.creatorAccess);
  // Publier ne se propose que là où l’on a le droit d’écrire.
  const writable = (marketplaces ?? []).filter((marketplace) => canWriteTo(access, marketplace.id));
  const snapshot = useShell((state) => state.snapshot);
  const modules = snapshot?.modules ?? NO_MODULES;
  const [opened, setOpened] = useState<Opened | null>(null);
  const summaryOf = (id: string) => modules.find((candidate) => candidate.id === id);
  const failed = (title: string) => (failure: unknown) =>
    notify({ title, description: errorMessage(failure), tone: "error" });

  const primary = (module: ModuleOverview): Action | null => {
    const update = updates.find((candidate) => candidate.module === module.module);
    if (update?.available && !update.blocked)
      return {
        id: "update",
        label: t.modules.dialogs.update,
        primary: true,
        onPress: () => setOpened({ kind: "update", module: module.module }),
      };
    const summary = summaryOf(module.module);
    if (summary && canPublish(module))
      return {
        id: "publish",
        label: t.modules.dialogs.publish,
        primary: true,
        onPress: () => setOpened({ kind: "publish", module: summary }),
      };
    return null;
  };

  const menu = (module: ModuleOverview): Action[] => {
    const summary = summaryOf(module.module);
    const imported = module.origin.kind === "marketplace";
    const update = updates.find((candidate) => candidate.module === module.module);
    const main = primary(module);
    return [
      ...(summary && canPublish(module) && main?.id !== "publish"
        ? [{ id: "publish", label: m.publish, onPress: () => setOpened({ kind: "publish", module: summary }) }]
        : []),
      { id: "configure", label: m.configure, onPress: () => openOnboarding(module.module, "first") },
      ...(imported && update?.rollback
        ? [
            {
              id: "rollback",
              label: m.rollback,
              confirm: {
                title: m.rollbackTitle(module.name),
                message: m.rollbackHint,
                confirmLabel: m.rollbackConfirm,
              },
              onPress: () =>
                moduleActions
                  .rollback(module.module)
                  .then(
                    (result) => notify({ title: m.rolledBack(module.name, result.to), tone: "success" }),
                    failed(t.modules.skillsTab.rollbackFailed),
                  ),
            } satisfies Action,
          ]
        : []),
      ...(imported
        ? [
            {
              id: "detach",
              label: m.detach,
              confirm: { title: m.detachTitle(module.name), message: m.detachHint, confirmLabel: m.detachConfirm },
              onPress: () => moduleActions.detach(module.module).catch(failed(m.detachFailed)),
            },
            ...(module.origin.edited
              ? []
              : [
                  {
                    id: "edit",
                    label: m.edit,
                    confirm: {
                      title: m.editTitle(module.name),
                      message: m.editHint(module.origin.name),
                      confirmLabel: m.editConfirm,
                    },
                    onPress: () => moduleActions.allowEdits(module.module).catch(failed(m.editFailed)),
                  },
                ]),
          ]
        : []),
      ...(summary && !imported
        ? [
            { id: "merge", label: m.merge, onPress: () => setOpened({ kind: "merge", module: summary }) },
            { id: "split", label: m.split, onPress: () => setOpened({ kind: "split", module: summary }) },
          ]
        : []),
      ...(summary && module.share && !module.share.linked
        ? [{ id: "share", label: m.link, onPress: () => setOpened({ kind: "share", module: summary }) }]
        : []),
      ...(summary
        ? [{ id: "export", label: m.export, onPress: () => exportModuleData(summary.id, summary.name) }]
        : []),
      ...(summary
        ? [
            {
              id: "uninstall",
              label: imported ? m.uninstall : m.delete,
              danger: true,
              onPress: () => setOpened({ kind: "uninstall", module: summary }),
            },
          ]
        : []),
    ];
  };

  const icons = (module: ModuleOverview): Action[] => {
    const open = openSectionOf(snapshot, module.module);
    return [
      {
        id: "settings",
        label: m.settings,
        icon: <Settings2 {...icon} />,
        onPress: () => openModuleSettings(module.module),
      },
      ...(open ? [{ id: "open", label: m.openPage, icon: <SquareArrowOutUpRight {...icon} />, onPress: open }] : []),
    ];
  };

  const openedUpdate =
    opened?.kind === "update" ? updates.find((update) => update.module === opened.module) : undefined;
  const close = () => setOpened(null);
  // Fermées, rien du tout : la page ne monte pas de place pour elles.
  const dialogs = opened ? (
    <>
      {openedUpdate ? (
        <UpdateDialog
          update={openedUpdate}
          onClose={close}
          onConfirm={async (replaceChanges) => {
            await applyUpdate(openedUpdate, replaceChanges);
            close();
          }}
        />
      ) : null}
      {opened?.kind === "uninstall" ? (
        <UninstallDialog
          module={opened.module}
          onClose={close}
          onConfirm={async (deleteData) => {
            await moduleActions.uninstall(opened.module.id, deleteData);
            close();
            closeModule();
            notify({
              title: m.removed(opened.module.name),
              description: deleteData ? m.dataDeleted : m.dataKept,
              tone: "success",
            });
          }}
        />
      ) : null}
      {opened?.kind === "publish" ? (
        <PublishDialog
          module={opened.module}
          marketplaces={writable}
          onManage={() => {
            close();
            openModules({ tab: "catalog" });
          }}
          onClose={close}
          onPublished={(version, marketplace) => {
            close();
            notify({
              title: m.publishedTitle(opened.module.name, version),
              description: m.publishedOn(marketplace.name),
              tone: "success",
            });
          }}
        />
      ) : null}
      {opened?.kind === "merge" ? (
        <MergeDialog
          module={opened.module}
          modules={modules}
          onClose={close}
          onMerged={(target) => {
            close();
            openModules({ module: target.id });
            notify({ title: m.merged(opened.module.name, target.name), description: m.undoable, tone: "success" });
          }}
        />
      ) : null}
      {opened?.kind === "split" ? (
        <SplitDialog
          module={opened.module}
          pages={modulePages(snapshot, opened.module.id)}
          onClose={close}
          onSplit={(_created, name) => {
            close();
            notify({ title: m.splitTitle(name), description: m.splitHint(opened.module.name), tone: "success" });
          }}
        />
      ) : null}
      {opened?.kind === "share" ? <ShareLinkDialog module={opened.module} onClose={close} /> : null}
      {opened?.kind === "updateAll" ? <UpdateAllDialog onClose={close} onChanged={async () => undefined} /> : null}
      {opened?.kind === "publishMany" ? (
        <PublishManyDialog
          marketplaces={writable}
          onManage={() => {
            close();
            openModules({ tab: "catalog" });
          }}
          onClose={close}
          onPublished={async () => undefined}
        />
      ) : null}
    </>
  ) : null;

  return {
    primary,
    menu,
    icons,
    update: async (update) => {
      if (!isPlain(update)) return setOpened({ kind: "update", module: update.module });
      await applyUpdate(update, false).catch(failed(t.modules.skillsTab.updateFailed));
    },
    uninstall: (module) => setOpened({ kind: "uninstall", module }),
    share: (module) => setOpened({ kind: "share", module }),
    publishMany: () => setOpened({ kind: "publishMany" }),
    updateAll: () => setOpened({ kind: "updateAll" }),
    dialogs,
  };
}

/** Icônes des actions de ligne qui en ont une : publier, mettre à jour. */
export function withRowIcon(action: Action): Action {
  if (action.id === "publish") return { ...action, primary: false, icon: <Upload {...icon} /> };
  if (action.id === "update") return { ...action, primary: false, icon: <Download {...icon} /> };
  return action;
}
