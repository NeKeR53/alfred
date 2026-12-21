/**
 * Calque des contenus (AP-4, AP-90) : plein écran, le système floute ce qui est derrière (effet natif de la fenêtre).
 * Chaque contenu préparé par l’agent a sa fenêtre, toujours le même cadre et sans bouton : côte à côte s’ils se lisent
 * ensemble, sinon l’un après l’autre. L’utilisateur dit ou écrit la suite ; la vraie pastille reste, nette, par-dessus.
 * Les passages repris de la mémoire sont surlignés (`Mark`), avec leurs sources. Une maquette ou une capture (`image`,
 * AP-57) se lit en arrière-plan : la feuille s’affiche sans l’attendre.
 */
import { type ReactNode, useEffect } from "react";
import { Mark, PreviewOverlay, type PreviewSheet, Stack, Text } from "socle-ui";
import { useT } from "../../i18n";
import { loadConversationImage } from "../agent/lib/chatImages";
import { useLoadedImages } from "../agent/transcript/LoadedImage";
import { closePreview, type PillShow, showInFront } from "./api";
import { FormattedText } from "./MessageSurface";
import { usePill } from "./store";

/** Une ligne du corps, découpée autour des passages surlignés qu’elle contient et qui n’ont pas encore servi. */
function markedLine(line: string, marks: NonNullable<PillShow["marks"]>, used: Set<string>, key: number): ReactNode[] {
  const found = marks
    .filter((mark) => !used.has(mark.text))
    .map((mark) => ({ ...mark, at: line.indexOf(mark.text) }))
    .filter((mark) => mark.at >= 0)
    .sort((a, b) => a.at - b.at);
  const parts: ReactNode[] = [];
  let cursor = 0;
  for (const mark of found) {
    if (mark.at < cursor) continue;
    used.add(mark.text);
    if (mark.at > cursor) parts.push(line.slice(cursor, mark.at));
    parts.push(
      <Mark key={`${key}-${mark.at}`} {...(mark.source ? { source: mark.source } : {})}>
        {mark.text}
      </Mark>,
    );
    cursor = mark.at + mark.text.length;
  }
  if (cursor < line.length) parts.push(line.slice(cursor));
  return parts;
}

/** Le corps, un paragraphe par ligne non vide, chaque passage repris d’une source surligné à sa première place. */
export function markedBody(show: PillShow): ReactNode[][] {
  const used = new Set<string>();
  return show.body
    .split("\n")
    .map((line) => line.trim())
    .filter((line) => line.length > 0)
    .map((line, index) => markedLine(line, show.marks ?? [], used, index));
}

/** Une image se cite par son chemin complet : aucun dossier de départ. */
const loadImage = (path: string) => loadConversationImage("", path);

/** Passages surlignés : du texte simple (un mail). Sinon, mis en forme : un plan, un ticket (AP-56). */
function SheetBody({ show }: { show: PillShow }) {
  if (!show.marks?.length) return show.body ? <FormattedText text={show.body} /> : null;
  return (
    <Stack gap={12}>
      {markedBody(show).map((line, index) => (
        // biome-ignore lint/suspicious/noArrayIndexKey: les lignes du corps ne changent pas d’ordre.
        <Text key={index}>{line}</Text>
      ))}
    </Stack>
  );
}

const refused = (error: unknown) => console.warn("Calque inchangé :", error);
const close = () => void closePreview().catch(refused);
const bringToFront = (item: string) => void showInFront(item).catch(refused);

export function OverlayWindow() {
  const p = useT().pill;
  const view = usePill((state) => state.view);

  useEffect(() => usePill.getState().bind(), []);

  const { preview, question } = view;
  const contents =
    preview && question?.id === preview.question
      ? question.items.flatMap(({ id, show }) => (show ? [{ id, show }] : []))
      : [];
  const { source } = useLoadedImages(
    contents.flatMap(({ show }) => (show.image ? [show.image] : [])),
    loadImage,
  );
  if (!preview || contents.length === 0) return null;
  const sheets = contents.map(({ id, show }): PreviewSheet => {
    // À qui, sur quoi : dit avant un envoi, même si l’agent a donné une petite ligne.
    const caption = [show.caption, ...(show.fields ?? []).map((field) => p.preview.field(field.label, field.value))]
      .filter(Boolean)
      .join(" · ");
    return {
      id,
      title: show.label,
      ...(caption ? { caption } : {}),
      ...(show.image ? { image: { alt: show.label, ...source(show.image) } } : {}),
      ...(show.sources?.length ? { sources: { label: p.preview.sources, items: show.sources } } : {}),
      children: <SheetBody show={show} />,
    };
  });
  return (
    <PreviewOverlay
      sheets={sheets}
      frontId={preview.item}
      arrangement={question?.together ? "row" : "stack"}
      clearEdge={view.below ? "top" : "bottom"}
      onBrowse={bringToFront}
      onDismiss={close}
    />
  );
}
