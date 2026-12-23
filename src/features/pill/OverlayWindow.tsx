/**
 * Calque des contenus (AP-4, AP-90, AP-119) : plein écran, le système floute ce qui est derrière (effet natif de la
 * fenêtre). Rien à presser : le contenu se lit, l’utilisateur dit ou écrit la suite ; la vraie pastille reste, nette,
 * par-dessus. Un contenu a sa feuille ; une réponse à juger garde le mail d’origine sur une ligne ; une suite de textes a
 * sa liste à gauche ; une suite d’images passe en présentation (`reading/arrange.ts`).
 * Seul ce qui est à l’écran se lit en entier ; une image (`image`, AP-57) se charge en arrière-plan.
 */
import { useEffect } from "react";
import { PreviewOverlay, type PreviewSheet } from "socle-ui";
import { loadConversationImage } from "../agent/lib/chatImages";
import { useLoadedImages } from "../agent/transcript/LoadedImage";
import { useMeetingSheets } from "../meetings/bigMeeting";
import { closePreview, type PillView, reduceMeeting, showInFront } from "./api";
import { arrangementOf } from "./reading/arrange";
import { useSheets } from "./reading/useSheets";
import { usePill } from "./store";

/** Une image se cite par son chemin complet : aucun dossier de départ. */
const loadImage = (path: string) => loadConversationImage("", path);

/** Images lues : celles des 13 vignettes de la bande, autour de celle de devant ; les autres quand on s’en approche. */
const STRIP = 13;

/** La première vignette de la bande, comme socle-ui la place. */
const stripStart = (count: number, front: number) =>
  Math.max(0, Math.min(front - Math.floor(STRIP / 2), count - STRIP));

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
  const { arrangement, mainId } = arrangementOf(contents, question?.together === true);
  const read = useSheets(contents, (id) => arrangement === "row" || arrangement === "recall" || id === preview?.item);
  if (view.meeting && !preview) return <BigMeeting meeting={view.meeting} side={place?.side ?? "bottom"} />;
  if (!preview || contents.length === 0) return null;
  const sheets = read.map((sheet, index): PreviewSheet => {
    const { image: path, label } = contents[index]?.show ?? {};
    if (!path) return sheet;
    // La feuille n’a pas de légende d’image : la raison d’un échec de lecture se lit dans la petite ligne.
    const { caption: failure, ...image } = source(path);
    const caption = [sheet.caption, failure].filter(Boolean).join(" · ");
    return { ...sheet, ...(caption ? { caption } : {}), image: { alt: label ?? sheet.title, ...image } };
  });
  return (
    <PreviewOverlay
      sheets={sheets}
      frontId={preview.item}
      arrangement={arrangement}
      {...(mainId ? { mainId } : {})}
      clearEdge={place?.side ?? "bottom"}
      onBrowse={bringToFront}
      onDismiss={close}
    />
  );
}
