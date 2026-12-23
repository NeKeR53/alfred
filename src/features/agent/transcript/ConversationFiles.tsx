import { lazy, Suspense, useState } from "react";
import { FileThumbnail, Stack } from "socle-ui";
import { useShownFile } from "../conversationViews";
import { conversationFileName, conversationFilePath } from "../lib/conversationFileKinds";
import { useConversationResources } from "./resources";
import { uniqueFiles } from "./turnFiles";

// L’aperçu d’un document ne se charge qu’à l’ouverture d’un fichier.
const FileModal = lazy(() => import("../panel/FilePanel").then((module) => ({ default: module.FileModal })));

/**
 * Fichiers produits ou cités par l’agent, en vignettes, dans son message ou sous son tour. Un clic ouvre le fichier dans
 * son onglet, à droite ; là où ce panneau n’est pas (page d’un module, fenêtre Agent détachée), dans une modale.
 */
export function ConversationFiles({
  files,
  label,
  direction = "row",
}: {
  files: readonly string[];
  label: string;
  /** `column` : à droite du texte. */
  direction?: "row" | "column";
}) {
  const { files: actions, conversation, cwd = "", openFile } = useConversationResources();
  const [opened, setOpened] = useState<string>();
  const beside = useShownFile(conversation);
  const shown = uniqueFiles(files);
  if (!shown.length) return null;
  return (
    <>
      <Stack as="ul" direction={direction} gap={16} align="start" wrap={direction === "row"} aria-label={label}>
        {shown.map((reference) => {
          const path = conversationFilePath(reference);
          return (
            <Stack as="li" key={path}>
              <FileThumbnail
                size="sm"
                name={conversationFileName(reference)}
                isSelected={beside === path}
                {...(actions ? { onPress: () => !openFile?.(reference) && setOpened(path) } : {})}
              />
            </Stack>
          );
        })}
      </Stack>
      {opened ? (
        <Suspense fallback={null}>
          <FileModal cwd={cwd} path={opened} onClose={() => setOpened(undefined)} />
        </Suspense>
      ) : null}
    </>
  );
}
