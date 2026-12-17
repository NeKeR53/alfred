/**
 * Gestes de réorganisation de la navigation : application optimiste d’un nouveau `layout`, écriture par
 * `space.updateLayout` (sans commit), retour en arrière si le backend refuse ; menus contextuels et dialogues de la coquille.
 */
import { ArrowDown, ArrowUp, EyeOff, icons, Pencil, Settings2, Shapes } from "lucide-react";
import { Fragment, type ReactNode, useCallback, useState } from "react";
import { type Action, Button, DropdownMenu, Modal, TextInput, useConfirm, useOpenForm, VisuallyHidden } from "socle-ui";
import { create } from "zustand";
import { PageHistoryDialog } from "../features/navigation/PageHistory";
import { openModuleSettings } from "../features/settings/open";
import { messages, useT } from "../i18n";
import { inTauri, invoke, openPageWindow } from "../lib/native";
import type { Snapshot } from "../lib/types";
import { IconPicker } from "./IconPicker";
import { isImageIcon } from "./icons";
import {
  baseReference,
  findPage,
  findSection,
  isTabHidden,
  type LayoutChange,
  movePage,
  pagesOf,
  project,
  renamePage,
  renameSection,
  reorderSections,
  reorderTabs,
  SETTINGS_SECTION,
  setPageHidden,
  setSectionHidden,
  setSectionIcon,
  shift,
} from "./navigationLayout";
import { notify } from "./notifications";
import { useShell } from "./store";

// ---------------------------------------------------------------------------------------------------------------
// Annonces aux lecteurs d’écran
// ---------------------------------------------------------------------------------------------------------------

const useAnnouncements = create<{ text: string; key: number }>(() => ({ text: "", key: 0 }));

export function announce(text: string) {
  useAnnouncements.setState((state) => ({ text, key: state.key + 1 }));
}

/** Région vivante où la coquille annonce le résultat d’un geste fait au clavier. */
export function NavigationAnnouncer() {
  const { text, key } = useAnnouncements();
  return (
    <VisuallyHidden as="div" live>
      <Fragment key={key}>{text}</Fragment>
    </VisuallyHidden>
  );
}

// ---------------------------------------------------------------------------------------------------------------
// Commits de la navigation
// ---------------------------------------------------------------------------------------------------------------

const errorText = (error: unknown) => (error instanceof Error ? error.message : String(error));

let queue: Promise<unknown> = Promise.resolve();
/** Change à chaque refus : les gestes calculés sur l’état refusé ne sont pas envoyés. */
let epoch = 0;
let inFlight = 0;

/**
 * Applique un geste : l’affichage change tout de suite, puis le backend écrit le `layout` complet dans alfred.json,
 * sans commit. En cas de refus, l’affichage revient à l’état d’avant et une notification l’explique.
 * Renvoie vrai si le geste a été enregistré.
 */
export function applyLayoutChange(build: (snapshot: Snapshot) => LayoutChange | null): Promise<boolean> {
  const previous = useShell.getState().snapshot;
  if (!previous) return Promise.resolve(false);
  const change = build(previous);
  if (!change) return Promise.resolve(false);
  const optimistic = project(previous, change.layout);
  useShell.setState({ snapshot: optimistic });
  if (change.announce) announce(change.announce);
  const startedAt = epoch;
  inFlight += 1;
  const run = queue.then(async () => {
    try {
      if (startedAt !== epoch) return false;
      try {
        const next = await invoke<Snapshot>("space.updateLayout", { layout: change.layout, message: change.message });
        // Un geste suivant déjà affiché garde la main ; sa propre réponse arrivera.
        if (inFlight === 1) useShell.setState({ snapshot: next });
        return true;
      } catch (error) {
        epoch += 1;
        useShell.setState({ snapshot: previous });
        notify({ tone: "error", title: messages().shell.navigation.notChanged, description: errorText(error) });
        return false;
      }
    } finally {
      inFlight -= 1;
    }
  });
  queue = run.catch(() => undefined);
  return run;
}

/** Supprime une page de son module, après confirmation de l’appelant. Refusé par le backend en lecture seule. */
export function deletePage(reference: string): Promise<boolean> {
  const previous = useShell.getState().snapshot;
  const found = previous ? findPage(previous, reference) : undefined;
  if (!previous || !found) return Promise.resolve(false);
  const without = (pages: Snapshot["settingsPages"]) => pages.filter((page) => page.reference !== reference);
  useShell.setState({
    snapshot: {
      ...previous,
      sections: previous.sections.map((section) => ({ ...section, pages: without(section.pages) })),
      settingsPages: without(previous.settingsPages),
    },
  });
  const run = queue.then(async () => {
    try {
      await invoke("space.deletePage", { reference });
      const text = messages().shell.navigation;
      announce(text.pageDeletedAnnounce(found.page.title));
      notify({ tone: "success", title: text.pageDeleted(found.page.title), description: text.undoable });
      await useShell
        .getState()
        .refresh()
        .catch(() => undefined);
      return true;
    } catch (error) {
      epoch += 1;
      useShell.setState({ snapshot: previous });
      notify({
        tone: "error",
        title: messages().shell.navigation.pageNotDeleted(found.page.title),
        description: errorText(error),
      });
      return false;
    }
  });
  queue = run.catch(() => undefined);
  return run;
}

// ---------------------------------------------------------------------------------------------------------------
// Icônes
// ---------------------------------------------------------------------------------------------------------------

export const ICON_NAME = /^[a-z0-9]+(-[a-z0-9]+)*$/;

/** Vrai si le nom désigne une icône Lucide (« list-checks »). */
export function iconExists(name: string): boolean {
  if (!ICON_NAME.test(name)) return false;
  const key = name
    .split("-")
    .map((part) => part.charAt(0).toUpperCase() + part.slice(1))
    .join("");
  return key in icons;
}

// ---------------------------------------------------------------------------------------------------------------
// Dialogue de renommage
// ---------------------------------------------------------------------------------------------------------------

/** Renomme une section ou une page. Un champ vide rend le nom d’origine du module. */
export function RenameDialog({
  title,
  initial,
  onSubmit,
  onClose,
}: {
  title: string;
  initial: string;
  onSubmit: (value: string) => void;
  onClose: () => void;
}) {
  const t = useT();
  const [value, setValue] = useState(initial);
  const submit = () => {
    onSubmit(value);
    onClose();
  };
  return (
    <Modal
      isOpen
      size="sm"
      title={title}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      footer={
        <>
          <Button onPress={onClose}>{t.common.cancel}</Button>
          <Button variant="primary" onPress={submit}>
            {t.shell.navigation.rename}
          </Button>
        </>
      }
    >
      <form
        onSubmit={(event) => {
          event.preventDefault();
          submit();
        }}
      >
        <TextInput
          label={t.shell.navigation.name}
          description={t.shell.navigation.nameDescription}
          value={value}
          onChange={setValue}
          autoComplete="off"
          maxLength={120}
          autoFocus
        />
      </form>
    </Modal>
  );
}

// ---------------------------------------------------------------------------------------------------------------
// Dialogue d’icône
// ---------------------------------------------------------------------------------------------------------------

/**
 * Change l’icône d’une section : une grille d’icônes avec une recherche, et « Par défaut » pour revenir à celle du
 * module (ou au logo du service).
 */
export function IconDialog({
  section,
  initial,
  logo,
  fallbackIcon,
  onSubmit,
  onClose,
}: {
  section: string;
  initial: string;
  /** Logo du service en place (adresse `data:`) : une icône le remplace, « Par défaut » le garde. */
  logo?: string | null;
  /** Icône Lucide du module, que « Par défaut » rend. */
  fallbackIcon?: string | null;
  onSubmit: (value: string) => void;
  onClose: () => void;
}) {
  const t = useT();
  const [value, setValue] = useState(iconExists(initial) ? initial : "");
  return (
    <Modal
      isOpen
      title={t.shell.navigation.iconOf(section)}
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      footer={
        <>
          <Button onPress={onClose}>{t.common.cancel}</Button>
          <Button
            variant="primary"
            onPress={() => {
              onSubmit(value);
              onClose();
            }}
          >
            {t.common.save}
          </Button>
        </>
      }
    >
      <IconPicker value={value} onChange={setValue} fallback={{ icon: fallbackIcon, iconUrl: logo }} />
    </Modal>
  );
}

// ---------------------------------------------------------------------------------------------------------------
// Menus de la coquille
// ---------------------------------------------------------------------------------------------------------------

type OpenDialog = { kind: "icon"; id: string } | { kind: "history"; reference: string };

const icon16 = (Icon: typeof Pencil) => <Icon size={16} aria-hidden="true" />;

const windowError = (error: unknown) =>
  notify({
    title: messages().shell.windowNotOpened,
    description: error instanceof Error ? error.message : String(error),
    tone: "error",
  });

/**
 * Menus et dialogues de la réorganisation : le menu « … » d’une section (Sidebar), les actions de la page affichée
 * (barre du haut, menu « … » de l’`ActionBar`). `elements` se rend une fois dans la coquille.
 */
export function useNavigationEditor() {
  const t = useT();
  const text = t.shell.navigation;
  const snapshot = useShell((state) => state.snapshot);
  const [dialog, setDialog] = useState<OpenDialog>();
  const confirm = useConfirm();
  const openForm = useOpenForm();

  const rename = useCallback(
    (title: string, initial: string, apply: (value: string) => void) =>
      void openForm({
        title,
        fields: [
          {
            name: "name",
            label: text.name,
            description: text.nameDescription,
            autoComplete: "off",
            maxLength: 120,
          },
        ],
        initialValues: { name: initial },
        submitLabel: text.rename,
        onSubmit: (values) => apply(String(values.name ?? "")),
      }),
    [openForm, text],
  );

  const askDelete = async (reference: string) => {
    const current = useShell.getState().snapshot;
    const found = current ? findPage(current, reference) : undefined;
    if (!current || !found) return;
    const { page } = found;
    if (page.readOnly) {
      const module = current.modules.find((candidate) => candidate.id === page.module)?.name ?? page.module;
      const hide = await confirm({
        title: text.cannotDelete(page.title),
        message: text.readOnly(module),
        confirmLabel: text.hidePage,
        tone: "default",
      });
      if (hide) void applyLayoutChange((state) => setPageHidden(state, reference, true));
      return;
    }
    const accepted = await confirm({
      title: text.deleteTitle(page.title),
      message: text.deleteMessage,
      confirmLabel: text.delete,
      tone: "danger",
    });
    if (accepted) void deletePage(reference);
  };

  /** Entrées du menu « … » d’une section de la navigation. */
  const sectionMenu = (id: string): ReactNode => {
    if (!snapshot) return null;
    const section = findSection(snapshot, id);
    if (!section) return null;
    // Importé d’un marketplace ou masqué, le module a sa fiche ; une section sans module connu n’en a pas.
    const module = snapshot.modules.find((candidate) => candidate.id === section.module);
    const order = snapshot.sections.filter((candidate) => !candidate.hidden).map((candidate) => candidate.id);
    const move = (offset: -1 | 1) => {
      const next = shift(order, id, offset);
      if (next) void applyLayoutChange((state) => reorderSections(state, next, id));
    };
    const index = order.indexOf(id);
    return (
      <>
        {module ? (
          <DropdownMenu.Item
            label={text.configureModule}
            icon={icon16(Settings2)}
            onAction={() => openModuleSettings(module.id)}
          />
        ) : null}
        <DropdownMenu.Item
          label={text.renameMenu}
          icon={icon16(Pencil)}
          onAction={() =>
            rename(
              text.renameSection(section.label),
              section.label,
              (value) => void applyLayoutChange((state) => renameSection(state, section.id, value)),
            )
          }
        />
        <DropdownMenu.Item
          label={text.changeIcon}
          icon={icon16(Shapes)}
          onAction={() => setDialog({ kind: "icon", id })}
        />
        <DropdownMenu.Item
          label={text.moveUp}
          icon={icon16(ArrowUp)}
          isDisabled={index <= 0}
          onAction={() => move(-1)}
        />
        <DropdownMenu.Item
          label={text.moveDown}
          icon={icon16(ArrowDown)}
          isDisabled={index < 0 || index >= order.length - 1}
          onAction={() => move(1)}
        />
        <DropdownMenu.Separator />
        <DropdownMenu.Item
          label={text.hideSection}
          icon={icon16(EyeOff)}
          onAction={() => void applyLayoutChange((state) => setSectionHidden(state, section.id, true))}
        />
      </>
    );
  };

  /** Actions de la page affichée (onglet), rangées dans le « … » de la barre du haut. */
  const pageActions = (reference: string, sectionId: string): Action[] => {
    if (!snapshot) return [];
    const found = findPage(snapshot, reference);
    if (!found) return [];
    const { page, section } = found;
    // Un onglet va dans n’importe quelle autre section ; une copie (`…@suffixe`) ne va pas dans les Réglages.
    const copy = page.reference.includes("@");
    const targets = snapshot.sections.filter((candidate) => candidate.id !== section?.id);
    const order = pagesOf(snapshot, sectionId)
      .filter((candidate) => !isTabHidden(snapshot, candidate))
      .map((candidate) => candidate.reference);
    const index = order.indexOf(reference);
    const moveTab = (offset: -1 | 1) => {
      const next = shift(order, reference, offset);
      if (!next) return;
      void applyLayoutChange((state) => {
        const all = pagesOf(state, sectionId).map((candidate) => candidate.reference);
        const visible = new Set(next);
        const queue = [...next];
        return reorderTabs(
          state,
          sectionId,
          all.map((id) => (visible.has(id) ? (queue.shift() ?? id) : id)),
          reference,
        );
      });
    };
    const destinations = [
      ...targets.map((target) => ({
        id: target.id,
        label: target.hidden ? text.hiddenSection(target.label) : target.label,
      })),
      ...(section && !copy ? [{ id: SETTINGS_SECTION, label: t.settings.title }] : []),
    ];
    const tabHidden = isTabHidden(snapshot, page);
    return [
      {
        // Page ouverte hors du menu (Ctrl+K, lien, fiche du module) : l’y mettre, elle et sa section.
        id: "page-show",
        label: t.modules.userPages.show,
        isHidden: !tabHidden && !section?.hidden,
        onPress: () => {
          if (section) void applyLayoutChange((state) => setSectionHidden(state, section.id, false));
          if (tabHidden) void applyLayoutChange((state) => setPageHidden(state, page.reference, false));
        },
      },
      {
        id: "page-rename",
        label: text.renameTab,
        onPress: () =>
          rename(
            text.renamePage(page.title),
            page.title,
            (value) => void applyLayoutChange((state) => renamePage(state, reference, value)),
          ),
      },
      {
        id: "page-window",
        label: t.shell.openInWindow,
        isHidden: !inTauri,
        onPress: () => void openPageWindow(page.reference).catch(windowError),
      },
      {
        id: "page-left",
        label: text.tabLeft,
        isHidden: order.length < 2,
        isDisabled: index <= 0,
        onPress: () => moveTab(-1),
      },
      {
        id: "page-right",
        label: text.tabRight,
        isHidden: order.length < 2,
        isDisabled: index < 0 || index >= order.length - 1,
        onPress: () => moveTab(1),
      },
      {
        id: "page-move",
        label: text.moveToSection,
        isHidden: destinations.length === 0,
        onPress: () =>
          void openForm({
            title: text.moveTitle(page.title),
            fields: [{ type: "select", name: "target", label: text.section, options: destinations, isRequired: true }],
            submitLabel: text.move,
            onSubmit: (values) => {
              const target = String(values.target ?? "");
              void applyLayoutChange((state) =>
                movePage(
                  state,
                  page.reference,
                  target === SETTINGS_SECTION ? { kind: "settings" } : { kind: "tab", section: target },
                ),
              );
            },
          }),
      },
      {
        id: "page-history",
        label: text.history,
        onPress: () => setDialog({ kind: "history", reference: baseReference(page.reference) }),
      },
      {
        id: "page-hide",
        label: text.hideTab,
        isHidden: tabHidden,
        onPress: () => {
          // L’onglet masqué laisse la place à son voisin, au lieu de rester ouvert hors du menu.
          const next = order.find((candidate) => candidate !== page.reference);
          if (next) useShell.getState().setActiveTab(sectionId, next);
          void applyLayoutChange((state) => setPageHidden(state, page.reference, true));
        },
      },
      {
        id: "page-delete",
        label: text.deletePage,
        // Une page d’un module installé ne se supprime pas : l’action explique et propose de la masquer.
        danger: !page.readOnly,
        confirm: page.readOnly
          ? undefined
          : {
              title: text.deleteTitle(page.title),
              message: text.deleteMessage,
              confirmLabel: text.delete,
            },
        onPress: () =>
          page.readOnly ? askDelete(baseReference(page.reference)) : deletePage(baseReference(page.reference)),
      },
    ];
  };

  let dialogElement: ReactNode = null;
  const closeDialog = () => setDialog(undefined);
  if (snapshot && dialog?.kind === "icon") {
    const section = findSection(snapshot, dialog.id);
    if (section)
      dialogElement = (
        <IconDialog
          section={section.label}
          initial={isImageIcon(section.icon) ? "" : (section.icon ?? "")}
          logo={section.iconUrl}
          onSubmit={(value) => {
            // Laisser le champ vide garde le logo en place : rien à enregistrer.
            if (value === "" && isImageIcon(section.icon)) return;
            void applyLayoutChange((state) => setSectionIcon(state, section.id, value));
          }}
          onClose={closeDialog}
        />
      );
  } else if (snapshot && dialog?.kind === "history") {
    const found = findPage(snapshot, dialog.reference);
    if (found) dialogElement = <PageHistoryDialog page={found.page} onClose={closeDialog} />;
  }

  return {
    sectionMenu,
    pageActions,
    rename,
    elements: (
      <>
        {dialogElement}
        <NavigationAnnouncer />
      </>
    ),
  };
}

export { SETTINGS_SECTION };
