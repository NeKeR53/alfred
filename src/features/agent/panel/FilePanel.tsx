/**
 * Un fichier de l’agent dans son onglet, à droite de la conversation : l’ouvrir, en enregistrer une copie, le voir. Son
 * nom est sur l’onglet, il ne se répète pas. Le même contenu sert dans une modale là où ce panneau n’est pas (page d’un
 * module, fenêtre Agent détachée).
 *
 * Chemin de chargement : les actions tout de suite ; le contenu se lit ensuite, sans les retenir.
 */
import { Button, EmptyState, Modal, Stack } from "socle-ui";
import { useT } from "../../../i18n";
import { imageFileType, loadConversationImage } from "../lib/chatImages";
import { conversationFileName, hasDocumentPreview } from "../lib/conversationFileKinds";
import { useAgents } from "../store";
import { conversationFileActions } from "../transcript/fileActions";
import { LoadedImage } from "../transcript/LoadedImage";
import { DocumentPreview } from "../transcript/PdfPreview";

function FileContent({ cwd, path }: { cwd: string; path: string }) {
  const t = useT();
  const files = conversationFileActions(cwd);
  const load = (reference: string) => loadConversationImage(cwd, reference);
  const name = conversationFileName(path);
  return (
    <Stack gap={16}>
      <Stack direction="row" gap={8} wrap>
        <Button size="sm" onPress={() => files.open(path)}>
          {t.common.open}
        </Button>
        <Button size="sm" onPress={() => files.save(path)}>
          {t.agent.files.saveAs}
        </Button>
      </Stack>
      {imageFileType(name) ? (
        <LoadedImage reference={path} alt={name} load={load} onSave={() => files.save(path)} />
      ) : hasDocumentPreview(path) ? (
        <DocumentPreview
          label={t.agent.files.previewOf(name)}
          name={name}
          source={path}
          generate={() => files.read(path)}
        />
      ) : (
        <EmptyState size="compact" title={t.agent.files.noPreview} />
      )}
    </Stack>
  );
}

export function FilePanel({ conversation, path }: { conversation: string; path: string }) {
  const cwd = useAgents((state) => state.loaded[conversation]?.cwd) ?? "";
  return (
    <Stack padding={16}>
      <FileContent cwd={cwd} path={path} />
    </Stack>
  );
}

export function FileModal({ cwd, path, onClose }: { cwd: string; path: string; onClose: () => void }) {
  return (
    <Modal isOpen size="lg" title={conversationFileName(path)} onOpenChange={(open) => !open && onClose()}>
      <FileContent cwd={cwd} path={path} />
    </Modal>
  );
}
