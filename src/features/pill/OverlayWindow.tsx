/**
 * Calque des contenus (AP-4, AP-90) : plein écran, le système floute ce qui est derrière (effet natif de la fenêtre).
 * Chaque contenu préparé par l’agent a sa fenêtre, toujours le même cadre et sans bouton : côte à côte s’ils se lisent
 * ensemble (3 au plus), sinon en présentation : un élément en grand, la bande des numéros, « 4 / 10 » (AP-92).
 * L’utilisateur dit ou écrit la suite ; la vraie pastille reste, nette, par-dessus.
 * Les passages repris de la mémoire sont surlignés (`Mark`), avec leurs sources. Une maquette ou une capture (`image`,
 * AP-57) se lit en arrière-plan : la feuille s’affiche sans l’attendre.
 */
import { type ReactNode, useEffect } from "react";
import { Mark, PreviewOverlay, type PreviewSheet, Stack, Text } from "socle-ui";
import { useT } from "../../i18n";
import { loadConversationImage } from "../agent/lib/chatImages";
import { useLoadedImages } from "../agent/transcript/LoadedImage";
import { useMeetingSheets } from "../meetings/bigMeeting";
import { closePreview, type PillShow, type PillView, reduceMeeting, showInFront } from "./api";
import { FormattedText } from "./FormattedText";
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

/** Côte à côte au plus : au-delà, ou sans « ensemble », la suite passe en présentation (AP-92). */
const MAX_TOGETHER = 3;
/** Images lues : celles des 13 vignettes de la bande, autour de celle de devant ; les autres quand on s’en approche. */
const STRIP = 13;

/** La première vignette de la bande, comme socle-ui la place. */
const stripStart = (count: number, front: number) =>
  Math.max(0, Math.min(front - Math.floor(STRIP / 2), count - STRIP));

function arrangementOf(count: number, together: boolean): "row" | "stack" | "present" {
  if (count === 1) return "stack";
  return together && count <= MAX_TOGETHER ? "row" : "present";
}

const refused = (error: unknown) => console.warn("Calque inchangé :", error);
const close = () => void closePreview().catch(refused);
const closeMeeting = () => void reduceMeeting().catch(refused);
const bringToFront = (item: string) => void showInFront(item).catch(refused);

/** La réunion en grand : la transcription en direct, avec le compte rendu à côté quand il existe. */
function BigMeeting({ meeting, side }: { meeting: NonNullable<PillView["meeting"]>; side: "top" | "bottom" }) {
  const sheets = useMeetingSheets(meeting.id, meeting.view);
  const [front] = sheets;
  if (!front) return null;
  return (
    <PreviewOverlay
      sheets={sheets}
      frontId={front.id}
      arrangement={sheets.length > 1 ? "row" : "stack"}
      clearEdge={side}
      onBrowse={() => undefined}
      onDismiss={closeMeeting}
    />
  );
}

export function OverlayWindow() {
  const p = useT().pill;
  const view = usePill((state) => state.view);
  const place = usePill((state) => state.place);

  useEffect(() => usePill.getState().bind(), []);

  const { preview, question } = view;
  const contents =
    preview && question?.id === preview.question
      ? question.items.flatMap(({ id, show }) => (show ? [{ id, show }] : []))
      : [];
  const frontIndex = Math.max(
    0,
    contents.findIndex(({ id }) => id === preview?.item),
  );
  const { source } = useLoadedImages(
    contents
      .slice(stripStart(contents.length, frontIndex), stripStart(contents.length, frontIndex) + STRIP)
      .flatMap(({ show }) => (show.image ? [show.image] : [])),
    loadImage,
  );
  if (view.meeting && !preview) return <BigMeeting meeting={view.meeting} side={place?.side ?? "bottom"} />;
  if (!preview || contents.length === 0) return null;
  const sheets = contents.map(({ id, show }): PreviewSheet => {
    // À qui, sur quoi : dit avant un envoi, même si l’agent a donné une petite ligne.
    // La feuille n’a pas de légende d’image : la raison d’un échec de lecture se lit ici.
    const { caption: failure, ...image } = show.image ? source(show.image) : {};
    const caption = [
      show.caption,
      ...(show.fields ?? []).map((field) => p.preview.field(field.label, field.value)),
      failure,
    ]
      .filter(Boolean)
      .join(" · ");
    return {
      id,
      title: show.label,
      ...(caption ? { caption } : {}),
      ...(show.image ? { image: { alt: show.label, ...image } } : {}),
      ...(show.sources?.length ? { sources: { label: p.preview.sources, items: show.sources } } : {}),
      // Une image seule, sans texte : elle se montre nue en présentation.
      ...(show.body || show.marks?.length ? { children: <SheetBody show={show} /> } : {}),
    };
  });
  return (
    <PreviewOverlay
      sheets={sheets}
      frontId={preview.item}
      arrangement={arrangementOf(sheets.length, question?.together === true)}
      clearEdge={place?.side ?? "bottom"}
      onBrowse={bringToFront}
      onDismiss={close}
    />
  );
}
