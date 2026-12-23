/**
 * Carnet d’un agent en lecture (AP-108) : ses notes, la plus récente d’abord, et le texte de celle choisie. L’agent seul
 * y écrit (`notebook_write`) ; ici rien ne se modifie. La liste et la note se lisent à part (`roster.notebook`) : la
 * modale s’ouvre sans les attendre, une panne se dit dans la modale.
 */
import { useEffect, useState } from "react";
import { Alert, Modal, Select, Stack, Text } from "socle-ui";
import { Markdown } from "socle-ui/markdown";
import { useT } from "../../../i18n";
import { errorMessage } from "../../../lib/errors";
import { invoke } from "../../../lib/native";

type Read<T> = { status: "loading" } | { status: "ready"; value: T } | { status: "error"; error: string };

export function NotebookModal({ agent, name, onClose }: { agent: string; name: string; onClose: () => void }) {
  const t = useT();
  const m = t.agentPanel.memory;
  const [notes, setNotes] = useState<Read<string[]>>({ status: "loading" });
  const [chosen, setChosen] = useState<string>();
  const [note, setNote] = useState<Read<string>>({ status: "loading" });

  useEffect(() => {
    let alive = true;
    invoke<{ notes: { path: string }[] }>("roster.notebook", { agent }).then(
      (read) => {
        if (!alive) return;
        const paths = (read?.notes ?? []).map((entry) => entry.path);
        setNotes({ status: "ready", value: paths });
        setChosen((current) => current ?? paths[0]);
      },
      (error: unknown) => alive && setNotes({ status: "error", error: errorMessage(error) }),
    );
    return () => {
      alive = false;
    };
  }, [agent]);

  useEffect(() => {
    if (!chosen) return;
    let alive = true;
    setNote({ status: "loading" });
    invoke<{ content: string }>("roster.notebook", { agent, path: chosen }).then(
      (read) => alive && setNote({ status: "ready", value: read?.content ?? "" }),
      (error: unknown) => alive && setNote({ status: "error", error: errorMessage(error) }),
    );
    return () => {
      alive = false;
    };
  }, [agent, chosen]);

  return (
    <Modal
      isOpen
      onOpenChange={(isOpen) => !isOpen && onClose()}
      title={m.modalTitle(name)}
      description={m.modalDescription}
      size="lg"
    >
      {notes.status === "error" ? (
        <Alert tone="danger" title={m.notRead}>
          {notes.error}
        </Alert>
      ) : notes.status === "loading" ? (
        <Text tone="muted">{m.reading}</Text>
      ) : notes.value.length === 0 ? (
        <Text tone="muted">{m.empty}</Text>
      ) : (
        <Stack gap={16}>
          <Select
            label={m.note}
            options={notes.value.map((path) => ({ id: path, label: path }))}
            value={chosen ?? null}
            onChange={(id) => id && setChosen(id)}
          />
          {note.status === "error" ? (
            <Alert tone="danger" title={m.notRead}>
              {note.error}
            </Alert>
          ) : note.status === "loading" ? (
            <Text tone="muted">{m.reading}</Text>
          ) : (
            <Markdown>{note.value}</Markdown>
          )}
        </Stack>
      )}
    </Modal>
  );
}
