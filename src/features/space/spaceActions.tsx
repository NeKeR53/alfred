import { type FormEvent, type ReactNode, useId, useState } from "react";
import { Button, Checkbox, Code, Modal, TextInput, useConfirm } from "socle-ui";
import { messages, useT } from "../../i18n";
import { Row, Stack, Text } from "../../kit";
import { errorMessage } from "../../lib/errors";
import { inTauri, pickFolder } from "../../lib/native";
import { notify } from "../../shell/notifications";
import { type RecentSpace, useShell } from "../../shell/store";
import { core } from "./core";
import { confirmLeaving } from "./switchGuard";

/** Dernier dossier d’un chemin : le nom que l’on reconnaît. */
export const folderName = (path: string) => path.split(/[\\/]/).filter(Boolean).pop() ?? path;

/** Tous les espaces connus, le plus récemment ouvert d’abord ; l’espace ouvert y figure toujours. */
export function spaceList(recent: RecentSpace[], open: { path: string; name: string } | null | undefined) {
  if (!open || recent.some((space) => space.path === open.path)) return recent;
  return [{ path: open.path, name: open.name, openedAt: "" }, ...recent];
}

type DialogMode = "create" | "open";

/**
 * Ce qu’on fait d’un espace de travail, depuis le menu de gauche comme depuis les Réglages : l’ouvrir (après la garde
 * des travaux en cours), ouvrir un autre dossier, en créer un, le renommer, le fermer, le supprimer. `elements` porte les
 * modales et doit être rendu par le composant qui utilise ces actions.
 */
/** Chemin de l’espace ouvert, lu à l’affichage. Hors du hook : React Compiler 1.0 y refuse `useShell.getState()`. */
const openSpacePath = () => useShell.getState().snapshot?.path ?? "";

export function useSpaceActions(onDialogClosed?: () => void) {
  const [busy, setBusy] = useState(false);
  const [dialog, setDialog] = useState<DialogMode>();
  const confirm = useConfirm();

  /**
   * Ouvre un espace après la garde : `true` quand il est ouvert (ou l’était déjà). `existing` pour un espace de la
   * liste : un dossier qui n’en est plus un est refusé au lieu d’être recréé vide.
   */
  const open = async (path: string, name?: string, existing = false): Promise<boolean> => {
    const shell = useShell.getState();
    if (path === shell.snapshot?.path) return true;
    const target = name ?? shell.recentSpaces.find((space) => space.path === path)?.name ?? folderName(path);
    if (!(await confirmLeaving(target, confirm))) return false;
    setBusy(true);
    const opened = await shell.openSpace(path, name, { existing }).then(
      () => true,
      (failure) => {
        notify({
          title: messages().spaceActions.openFailed,
          description: errorMessage(failure),
          tone: "error",
        });
        return false;
      },
    );
    setBusy(false);
    return opened;
  };

  const openOther = async () => {
    if (!inTauri) {
      setDialog("open");
      return;
    }
    const path = await pickFolder(messages().spaceActions.pickFolder);
    if (path) await open(path);
  };

  /** Le nom seul, jamais le dossier. Un refus du cœur rejette : la saisie reste ouverte, et la raison se lit. */
  const rename = async (space: RecentSpace, name: string) => {
    const result = await core.spacesRename<{ name: string }>({ path: space.path, name }).catch((failure) => {
      notify({ title: messages().spaceActions.renameFailed, description: errorMessage(failure), tone: "error" });
      throw failure;
    });
    const shell = useShell.getState();
    shell.renameRecent(space.path, result.name);
    if (shell.snapshot?.path === space.path) await shell.refresh();
  };

  /** Revient à l’accueil, après la garde des travaux en cours. Rien n’est effacé : l’espace se rouvre d’un clic. */
  const close = async () => {
    if (!(await confirmLeaving(messages().spaceActions.home, confirm))) return;
    setBusy(true);
    await useShell
      .getState()
      .closeSpace()
      .catch((failure) =>
        notify({ title: messages().space.notClosed, description: errorMessage(failure), tone: "error" }),
      );
    setBusy(false);
  };

  /**
   * Retire un espace fermé de la liste ; son dossier ne part à la corbeille que si on l’a coché.
   */
  const remove = async (space: RecentSpace) => {
    const choice = { trash: false };
    const t = messages().spaceActions;
    const confirmed = await confirm({
      title: t.deleteTitle(space.name),
      tone: "danger",
      confirmLabel: messages().common.delete,
      message: (
        <RemoveMessage
          space={space}
          onTrashChange={(trash) => {
            choice.trash = trash;
          }}
        />
      ),
    });
    if (!confirmed) return;
    useShell.getState().forgetSpace(space.path);
    if (!choice.trash) {
      notify({
        title: t.forgotten(space.name),
        description: t.forgottenDescription,
        tone: "success",
      });
      return;
    }
    try {
      await core.spacesTrash({ path: space.path });
      notify({
        title: t.trashed(space.name),
        description: t.trashedDescription,
        tone: "success",
      });
    } catch (failure) {
      notify({
        title: t.trashFailed,
        description: t.trashFailedDescription(errorMessage(failure)),
        tone: "error",
      });
    }
  };

  const elements: ReactNode = (
    <>
      {dialog ? (
        <SpaceDialog
          mode={dialog}
          near={openSpacePath()}
          onSubmit={open}
          onClose={() => {
            setDialog(undefined);
            onDialogClosed?.();
          }}
        />
      ) : null}
    </>
  );

  return {
    busy,
    open,
    openOther: () => void openOther(),
    create: () => setDialog("create"),
    rename,
    close: () => void close(),
    remove: (space: RecentSpace) => void remove(space),
    elements,
  };
}

/** Message de la confirmation de suppression : ce qui se passe, et la corbeille en option, dossier nommé. */
function RemoveMessage({ space, onTrashChange }: { space: RecentSpace; onTrashChange: (trash: boolean) => void }) {
  const [trash, setTrash] = useState(false);
  const t = useT().spaceActions;
  return (
    <Stack gap="sm">
      <Text>{trash ? t.removeTrash : t.removeKeep}</Text>
      <Checkbox
        isSelected={trash}
        onChange={(checked) => {
          setTrash(checked);
          onTrashChange(checked);
        }}
      >
        {t.alsoTrash}
      </Checkbox>
      <Code>{space.path}</Code>
    </Stack>
  );
}

/** Nom du dossier où est rangé un dossier : « Documents ». Rien à la racine d’un disque. */
export const parentName = (path: string) => path.split(/[\\/]/).filter(Boolean).at(-2);

/** Dossier parent d’un chemin, séparateur compris (« /Users/a/ » pour « /Users/a/Alfred »). */
function parentOf(path: string) {
  const index = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return index >= 0 ? path.slice(0, index + 1) : "";
}

/**
 * Créer un espace (un nom, un dossier), ou en ouvrir un en écrivant son chemin quand le sélecteur de dossiers n’est
 * pas disponible. Le dossier d’un nouvel espace suit son nom, à côté de l’espace ouvert, tant qu’on ne l’a pas changé.
 */
function SpaceDialog({
  mode,
  near,
  onSubmit,
  onClose,
}: {
  mode: DialogMode;
  /** Chemin de l’espace ouvert : un nouvel espace se crée à côté. */
  near: string;
  onSubmit: (path: string, name?: string) => Promise<boolean>;
  onClose: () => void;
}) {
  const formId = useId();
  const all = useT();
  const t = all.spaceActions;
  const parent = parentOf(near);
  const [name, setName] = useState("");
  const [path, setPath] = useState(mode === "open" ? parent : "");
  const [pathEdited, setPathEdited] = useState(mode === "open");
  const [busy, setBusy] = useState(false);
  const shownPath = pathEdited ? path : name.trim() ? `${parent}${name.trim()}` : "";
  const text = t.dialog[mode];

  const submit = async (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    if (busy) return;
    const target = shownPath.trim();
    if (!target) return;
    setBusy(true);
    const done = await onSubmit(target, mode === "create" && name.trim() ? name.trim() : undefined);
    setBusy(false);
    if (done) onClose();
  };

  const browse = async () => {
    const selected = await pickFolder(mode === "create" ? t.pickParent : t.pickFolder);
    if (!selected) return;
    const separator = selected.includes("\\") ? "\\" : "/";
    setPath(mode === "create" && name.trim() ? `${selected}${separator}${name.trim()}` : selected);
    setPathEdited(true);
  };

  return (
    <Modal
      isOpen
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
      size="sm"
      title={text.title}
      isBusy={busy}
      footer={
        <>
          <Button isDisabled={busy} onPress={onClose}>
            {all.common.cancel}
          </Button>
          <Button variant="primary" type="submit" form={formId} isPending={busy} isDisabled={!shownPath.trim()}>
            {text.submit}
          </Button>
        </>
      }
    >
      <form id={formId} noValidate onSubmit={(event) => void submit(event)}>
        <Stack gap="md">
          {mode === "create" ? (
            <TextInput label={t.name} isRequired value={name} autoComplete="off" autoFocus onChange={setName} />
          ) : null}
          <Stack gap="xs">
            <TextInput
              label={t.folder}
              isRequired
              value={shownPath}
              autoComplete="off"
              autoFocus={mode === "open"}
              description={mode === "create" ? t.createDescription : t.openDescription}
              onChange={(value) => {
                setPath(value);
                setPathEdited(true);
              }}
            />
            {inTauri ? (
              <Row>
                <Button size="sm" onPress={() => void browse()}>
                  {t.browse}
                </Button>
              </Row>
            ) : null}
          </Stack>
        </Stack>
      </form>
    </Modal>
  );
}
