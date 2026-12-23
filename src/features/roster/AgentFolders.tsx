/**
 * Rubrique « Dossiers » de la fiche d’un agent (AP-16) : les dossiers du poste qu’il lit en plus de son espace, chacun
 * en lecture et écriture (d’office) ou en lecture seule. Ils se gardent dans la base d’Alfred, sur ce poste, jamais dans
 * l’espace (`agent_folders.rs`) ; chaque harnais les impose au message suivant (Claude, Codex, OpenCode).
 *
 * Chemin de chargement : la fiche s’affiche sans attendre ; la liste d’un agent existant se lit à part, dans la base
 * (`roster.folders.list`), puis se relit quand un dossier est donné ailleurs (`roster:changed`). Les dossiers introuvables
 * arrivent ensuite (`roster.folders.check`) : un partage qui ne répond pas ne retient que cette mention. Tant que la liste
 * n’est pas lue (ou en panne), on ne peut pas l’éditer et l’enregistrement ne l’envoie pas : elle reste telle quelle.
 */
import { FolderPlus, Trash2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { Button, List, Stack, Text } from "socle-ui";
import { useT } from "../../i18n";
import { errorMessage } from "../../lib/errors";
import { invoke, onNativeEvent, pickFolder } from "../../lib/native";
import { onCoreCatchUp } from "../../shell/coreLag";

export interface FolderDraft {
  path: string;
  label: string;
  writable: boolean;
}

/** Ce qui gêne un dossier : introuvable, fermé par le système, ou donné en écriture là où le système ne la permet pas. */
export type FolderTrouble = "missing" | "refused" | "unwritable";
/** Par chemin ; un dossier sans rien à dire n’y est pas. */
export type FolderTroubles = Readonly<Record<string, FolderTrouble>>;

export type FoldersState = { status: "loading" } | { status: "ready" } | { status: "error"; error: string };

/** Ligne du dossier de l’agent : aucun chemin du poste ne porte cet identifiant. */
const OWN_FOLDER = "own";

/** Ce que la ligne dit d’un dossier gêné. L’écriture refusée ne compte plus quand il passe en lecture seule. */
export function folderNote(
  f: { folderTrouble: Record<FolderTrouble, string> },
  folder: { path: string; writable: boolean },
  troubles: FolderTroubles,
): string | undefined {
  const trouble = troubles[folder.path];
  return trouble && (trouble !== "unwritable" || folder.writable) ? f.folderTrouble[trouble] : undefined;
}

/** Nom montré d’un dossier : son dernier segment, comme le cœur. */
export function folderLabel(path: string): string {
  return path.split(/[\\/]/).filter(Boolean).at(-1) ?? path;
}

/**
 * Les dossiers de la fiche : lus pour un agent existant, vides pour un nouveau. `draft` vaut `undefined` tant que la
 * liste n’est pas lue ; l’enregistrement n’envoie alors pas `folders` (le cœur les garde). Un dossier donné ailleurs (carte
 * d’accord, Alfred) entre dans la liste, sans écraser ce qui est en cours d’édition.
 */
export function useAgentFolders(agent: string | undefined) {
  const [state, setState] = useState<FoldersState>(agent ? { status: "loading" } : { status: "ready" });
  const [draft, setDraft] = useState<FolderDraft[] | undefined>(agent ? undefined : []);
  const [troubles, setTroubles] = useState<FolderTroubles>({});
  const [touched, setTouched] = useState(false);
  /** `known` : chemins de la dernière lecture ; `edits` : changements faits ici, `0` une fois enregistrés. */
  const seen = useRef<{ known: string[]; edits: number; read: () => void }>({ known: [], edits: 0, read: () => {} });
  useEffect(() => {
    if (!agent) return;
    const now = seen.current;
    let last = 0;
    const read = () => {
      last += 1;
      const turn = last;
      const failed = (error: unknown) => {
        if (turn === last) setState({ status: "error", error: errorMessage(error) });
      };
      invoke<FolderDraft[] | null>("roster.folders.list", { agent }).then((answer) => {
        if (turn !== last) return;
        const list = (answer ?? []).map(({ path, label, writable }) => ({ path, label, writable }));
        const added = list.filter((folder) => !now.known.includes(folder.path));
        now.known = list.map((folder) => folder.path);
        setDraft((shown) =>
          now.edits && shown
            ? [...shown, ...added.filter((folder) => !shown.some((known) => known.path === folder.path))]
            : list,
        );
        setState({ status: "ready" });
        if (!list.length) return setTroubles({});
        // Sans réponse, rien n’est affirmé : le dossier garde sa ligne. Une panne se dit, la liste reste.
        invoke<FolderTroubles | null>("roster.folders.check", { agent }).then(
          (found) => turn === last && setTroubles(found ?? {}),
          failed,
        );
      }, failed);
    };
    now.read = read;
    read();
    const stops = [
      onNativeEvent("roster:changed", (payload) => {
        const change = payload as { agent?: string; folders?: boolean } | null;
        if (change?.folders && change.agent === agent) read();
      }),
      onCoreCatchUp(read),
    ];
    return () => {
      last = -1;
      for (const stop of stops) stop();
    };
  }, [agent]);
  /** Change la liste ; rend de quoi dire que ce changement est enregistré (ou refusé) : la liste du cœur fait alors foi. */
  const edit = (next: FolderDraft[]) => {
    const now = seen.current;
    now.edits += 1;
    const mine = now.edits;
    setDraft(next);
    setTouched(true);
    return () => {
      if (now.edits !== mine) return;
      now.edits = 0;
      setTouched(false);
      now.read();
    };
  };
  /** Ce que `roster.save` reçoit : seulement une liste lue et changée. */
  const toSave = touched && draft ? draft.map(({ path, writable }) => ({ path, writable })) : undefined;
  return { state, draft, troubles, edit, toSave };
}

export function AgentFolders({
  name,
  state,
  draft,
  troubles,
  home,
  onChange,
}: {
  name: string;
  state: FoldersState;
  draft: FolderDraft[] | undefined;
  /** Un dossier gêné reste dans la liste, et sa ligne le dit. */
  troubles: FolderTroubles;
  /** Son dossier principal : celui de son fil, sinon l’espace. */
  home: string;
  onChange: (next: FolderDraft[]) => void;
}) {
  const t = useT();
  const f = t.roster.form;
  const folders = draft ?? [];

  const add = async () => {
    const path = await pickFolder(f.pickFolder);
    if (!path || folders.some((folder) => folder.path === path)) return;
    onChange([...folders, { path, label: folderLabel(path), writable: true }]);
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
          { id: OWN_FOLDER, title: f.ownFolder, ...(home ? { subtitle: home } : {}), meta: f.readWrite },
          ...folders.map((folder) => ({
            id: folder.path,
            title: folder.label,
            subtitle: folder.path,
            meta: folderNote(f, folder, troubles) ?? (folder.writable ? f.readWrite : f.readOnly),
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
