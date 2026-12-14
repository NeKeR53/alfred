import { Accordion, Button, Stack as SocleStack, Text as SocleText } from "socle-ui";
import { useT } from "../../../i18n";
import { Row, Stack, Text } from "../../../kit";
import { conversationFileName, conversationFilePath, hasDocumentPreview } from "../lib/conversationFileKinds";
import { DocumentPreview } from "./PdfPreview";
import { useConversationResources } from "./resources";

/**
 * Fichier produit ou cité par l’agent, repris de `ConversationFile` de OneApp : son nom (sans carte : `coquille.json`), son dossier,
 * l’ouverture avec l’application du système, l’enregistrement d’une copie et l’aperçu d’un PDF, d’un document Word, d’une présentation ou d’un classeur.
 */
function ConversationFile({ reference }: { reference: string }) {
  const t = useT();
  const { files } = useConversationResources();
  const label = conversationFileName(reference);
  const folder = conversationFilePath(reference).split(/[\\/]/).slice(0, -1).join("/");
  return (
    <Stack gap="sm">
      <SocleText as="h3">{label}</SocleText>
      <Stack gap="sm">
        {folder ? (
          <Text tone="muted" size="meta">
            {folder}
          </Text>
        ) : null}
        {files ? (
          <Row gap="sm">
            <Button size="sm" aria-label={t.agent.files.openNamed(label)} onPress={() => files.open(reference)}>
              {t.common.open}
            </Button>
            <Button size="sm" aria-label={t.agent.files.saveCopyOf(label)} onPress={() => files.save(reference)}>
              {t.agent.files.saveAs}
            </Button>
          </Row>
        ) : null}
        {files && hasDocumentPreview(reference) ? (
          <Accordion title={t.agent.files.preview}>
            <DocumentPreview
              label={t.agent.files.previewOf(label)}
              name={label}
              source={reference}
              generate={() => files.read(reference)}
            />
          </Accordion>
        ) : null}
      </Stack>
    </Stack>
  );
}

/** Documents produits ou cités par l’agent, montrés sous le message ou sous le tour. */
export function ConversationFiles({ files, label }: { files: readonly string[]; label: string }) {
  const shown = [...new Set(files)];
  if (!shown.length) return null;
  return (
    <SocleStack as="section" aria-label={label}>
      <Stack gap="sm">
        {shown.map((reference) => (
          <ConversationFile key={reference} reference={reference} />
        ))}
      </Stack>
    </SocleStack>
  );
}
