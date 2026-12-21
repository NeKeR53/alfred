/**
 * Rubrique « Dossiers » de la fiche d’un agent (AP-16) : les dossiers du poste qu’il lit en plus de son espace, chacun
 * en lecture seule ou en lecture et écriture. Ils se gardent dans la base d’Alfred, sur ce poste, jamais dans l’espace
 * (`agent_folders.rs`) ; chaque harnais les impose à la session suivante (Claude, Codex, OpenCode).
 *
 * Chemin de chargement : la fiche s’affiche sans attendre ; la liste d’un agent existant se lit à part
 * (`roster.folders.list`), car un dossier sur un partage lent ne doit retenir que cette rubrique. Tant qu’elle n’est
 * pas lue (ou en panne), on ne peut pas l’éditer et l’enregistrement ne l’envoie pas : elle reste telle quelle.
 */
import { FolderPlus, Trash2 } from "lucide-react";
import { useEffect, useState } from "react";
import { Button, List, Stack, Text } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke, pickFolder } from "../../lib/native";

export interface FolderDraft {
  path: string;
  label: string;
  writable: boolean;
}

export type FoldersState = { status: "loading" } | { status: "ready" } | { status: "error"; error: string };

/** Ligne du dossier de l’agent : aucun chemin du poste ne porte cet identifiant. */
const OWN_FOLDER = "own";

/** Nom montré d’un dossier : son dernier segment, comme le cœur. */
export function folderLabel(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).at(-1) ?? path;
}

/**
 * Les dossiers de la fiche : lus pour un agent existant, vides pour un nouveau. `draft` vaut `undefined` tant que la
 * liste n’est pas lue ; l’enregistrement n’envoie alors pas `folders` (le cœur les garde).
 */
export function useAgentFolders(agent: string | undefined) {
  const [state, setState] = useState<FoldersState>(agent ? { status: "loading" } : { status: "ready" });
  const [draft, setDraft] = useState<FolderDraft[] | undefined>(agent ? undefined : []);
  const [touched, setTouched] = useState(false);
  useEffect(() => {
    if (!agent) return;
    let alive = true;
    invoke<FolderDraft[] | null>("roster.folders.list", { agent }).then(
      (list) => {
        if (!alive) return;
        setDraft((list ?? []).map(({ path, label, writable }) => ({ path, label, writable })));
        setState({ status: "ready" });
      },
      (error: unknown) => alive && setState({ status: "error", error: errorMessage(error) }),
    );
    return () => {
      alive = false;
    };
  }, [agent]);
  const edit = (next: FolderDraft[]) => {
    setDraft(next);
    setTouched(true);
  };
  /** Ce que `roster.save` reçoit : seulement une liste lue et changée. */
  const toSave = touched && draft ? draft.map(({ path, writable }) => ({ path, writable })) : undefined;
  return { state, draft, edit, toSave };
}

export function AgentFolders({
  name,
  state,
  draft,
  onChange,
}: {
  name: string;
  state: FoldersState;
  draft: FolderDraft[] | undefined;
  onChange: (next: FolderDraft[]) => void;
}) {
  const t = useT();
  const f = t.roster.form;
  const folders = draft ?? [];

  const add = async () => {
    const path = await pickFolder(f.pickFolder);
    if (!path || folders.some((folder) => folder.path === path)) return;
    // Lecture seule d’abord : l’écriture se donne en plus, sur la ligne.
    onChange([...folders, { path, label: folderLabel(path), writable: false }]);
  };

  const help =
    state.status === "loading" ? f.foldersLoading : state.status === "error" ? f.foldersFailed(state.error) : undefined;

  return (
    <Stack gap={8} data-test="agent-folders">
      <Text as="h3" weight="medium">
        {f.folders}
      </Text>
      {help ? (
        <Text size="meta" tone={state.status === "error" ? "danger" : "muted"}>
          {help}
        </Text>
      ) : null}
      <List
        label={f.foldersOf(name.trim() || f.newTitle)}
        selectionMode="none"
        items={[
          // Le sien, fourni d’office : il ne se retire pas.
          { id: OWN_FOLDER, title: f.ownFolder },
          ...folders.map((folder) => ({
            id: folder.path,
            title: folder.label,
            subtitle: folder.path,
            meta: folder.writable ? f.readWrite : f.readOnly,
          })),
        ]}
        itemAction={(item) =>
          item.id === OWN_FOLDER
            ? undefined
            : {
                icon: <Trash2 size={16} aria-hidden="true" />,
                label: f.removeFolder(item.title),
                onPress: () => onChange(folders.filter((folder) => folder.path !== item.id)),
              }
        }
        itemToggle={(item) =>
          item.id === OWN_FOLDER
            ? undefined
            : {
                label: f.allowWrite(item.title),
                isSelected: folders.find((folder) => folder.path === item.id)?.writable ?? false,
                onChange: (writable: boolean) =>
                  onChange(folders.map((folder) => (folder.path === item.id ? { ...folder, writable } : folder))),
              }
        }
      />
      <Stack direction="row" justify="start">
        <Button
          icon={<FolderPlus size={16} aria-hidden="true" />}
          isDisabled={draft === undefined}
          onPress={() => void add()}
        >
          {f.addFolder}
        </Button>
      </Stack>
    </Stack>
  );
}
